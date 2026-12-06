using System.Globalization;
using System.Text;
using ImageViewer.Helpers;
using ImageViewer.Models;
using SharpCompress.Archives;
using SharpCompress.Archives.Zip;
using SharpCompress.Common;
using SharpCompress.Readers;

namespace ImageViewer.Services.ImageSources;

/// <summary>
/// 압축 파일(ZIP · CBZ · 7z · CB7 · RAR · CBR · TAR · CBT) 내부 이미지 소스. 압축을 풀어 두지 않고 항목을 읽는다.
/// 아카이브와 파일 스트림의 수명은 이 객체가 관리하며,
/// 단일 파일 스트림을 공유하므로 항목 읽기는 직렬화한 뒤 메모리 스트림으로 복사해 반환한다.
///
/// 솔리드 압축(7z 기본값, 솔리드 RAR)은 여러 파일을 한 덩어리로 압축하므로 중간 항목을 읽으려면 그 앞을 모두 풀어야 한다.
/// - 같은 이미지를 썸네일 · 미리 읽기 · 원본 다시 읽기로 여러 번 여므로, 푼 이미지 파일을 크기 제한 캐시에 보관한다.
/// - 항목을 하나씩 열 수 없는 형식(솔리드 RAR)은 앞으로만 읽는 순차 리더를 열어 두고 지나가는 이미지를 캐시에 담는다
///   (<see cref="SolidReader"/>). 앞으로 넘겨 보면 압축을 한 번만 풀고, 캐시에서 밀려난 앞쪽 이미지로 돌아갈 때만 처음부터 다시 읽는다.
///   (SharpCompress 의 7z 순차 리더는 항목마다 처음부터 다시 풀기 때문에 7z 는 항목을 직접 연다)
/// </summary>
public sealed class ArchiveImageSource : IImageSource
{
    /// <summary>항목 하나를 담을 수 있는 최대 크기 (메모리 스트림 · 배열 한도, 약 2GB).</summary>
    internal static readonly long MaxEntryBytesLimit = Array.MaxLength;

    /// <summary>
    /// 메모리 스트림을 미리 잡아 두는 최대 크기. 헤더의 크기 값은 압축 파일을 만든 쪽이 마음대로 적을 수 있으므로
    /// 그만큼 한 번에 잡지 않고, 이보다 큰 항목은 읽으면서 늘린다.
    /// </summary>
    internal const int MaxInitialCapacity = 16 * 1024 * 1024;

    /// <summary>솔리드 압축에서 지나간 이미지를 보관하는 캐시 크기 (압축된 이미지 파일 바이트 기준).</summary>
    internal const long SolidCacheBytes = 256L * 1024 * 1024;

    /// <summary>
    /// 솔리드가 아닌 압축 파일(ZIP · TAR 등)에서 푼 이미지 파일을 보관하는 캐시 크기.
    /// 같은 이미지를 썸네일 · 미리 읽기 · 화면 표시 · 원본 다시 읽기로 여러 번 여는데, 매번 압축을 풀지 않게 한다.
    /// </summary>
    internal const long ArchiveCacheBytes = 128L * 1024 * 1024;

    private readonly string _archivePath;
    private readonly long _maxEntryBytes;
    private readonly long _solidCacheBytes;
    private readonly SemaphoreSlim _gate = new(1, 1);

    /// <summary>Dispose 때 진행 중인 읽기를 멈추게 한다.</summary>
    private readonly CancellationTokenSource _disposeCts = new();
    private FileStream? _fileStream;
    private IArchive? _archive;
    private Dictionary<string, IArchiveEntry>? _entries;

    /// <summary>솔리드 압축에서 푼 이미지 파일 캐시 (솔리드가 아니면 null).</summary>
    private EntryCache? _cache;

    /// <summary>항목을 하나씩 열 수 없는 솔리드 압축(솔리드 RAR)에서 쓰는 순차 리더.</summary>
    private SolidReader? _solid;

    /// <summary>솔리드 7z 블록을 한 번만 풀며 읽는 리더 (7z 가 아니거나 SharpCompress 구조를 읽을 수 없으면 null).</summary>
    private SevenZipBlockReader? _sevenZip;
    private volatile bool _disposed;

    static ArchiveImageSource()
    {
        // ZIP 파일명 기본 인코딩(OEM 코드 페이지, 한국어 Windows 는 CP949)을 사용하기 위해 등록
        Encoding.RegisterProvider(CodePagesEncodingProvider.Instance);
    }

    /// <param name="solidCacheBytes">솔리드 압축에서 푼 이미지 파일을 보관할 캐시 크기.</param>
    public ArchiveImageSource(string archivePath, long maxEntryBytes = 512L * 1024 * 1024, long solidCacheBytes = SolidCacheBytes)
    {
        _archivePath = archivePath;
        _maxEntryBytes = Math.Clamp(maxEntryBytes, 1, MaxEntryBytesLimit);
        _solidCacheBytes = Math.Max(0, solidCacheBytes);
        Info = new ImageSourceInfo(archivePath, ImageSourceType.Zip);
    }

    public ImageSourceInfo Info { get; }

    /// <summary>테스트용: 열린 압축 파일의 형식과 솔리드 여부.</summary>
    internal (ArchiveType Type, bool IsSolid)? ArchiveKind => _archive is { } a ? (a.Type, a.IsSolid) : null;

    /// <summary>테스트용: 솔리드 압축을 처음부터 다시 읽은 횟수.</summary>
    internal int SolidRestarts => _solid?.Restarts ?? 0;

    /// <summary>테스트용: 7z 블록 리더를 쓰는지, 블록을 처음부터 다시 푼 횟수.</summary>
    internal (bool Active, int Restarts) SevenZipBlocks => (_sevenZip is not null, _sevenZip?.BlockRestarts ?? 0);

    public async Task<IReadOnlyList<ImageInfo>> GetImagesAsync(CancellationToken cancellationToken)
    {
        using var linked = LinkWithDispose(cancellationToken);
        var ct = linked.Token;
        await _gate.WaitAsync(ct).ConfigureAwait(false);
        try
        {
            return await Task.Run(() => ReadEntries(ct), ct).ConfigureAwait(false);
        }
        finally
        {
            ReleaseGate();
        }
    }

    private CancellationTokenSource LinkWithDispose(CancellationToken cancellationToken)
    {
        ObjectDisposedException.ThrowIf(_disposed, this);
        return CancellationTokenSource.CreateLinkedTokenSource(cancellationToken, _disposeCts.Token);
    }

    /// <summary>읽기를 마치고 잠금을 푼다. 그사이 Dispose 되었으면 여기서 아카이브를 닫는다.</summary>
    private void ReleaseGate()
    {
        _gate.Release();
        CloseIfDisposed();
    }

    /// <summary>
    /// Dispose 되었고 진행 중인 읽기가 없으면 아카이브를 닫는다.
    /// Dispose 와 읽기를 마친 쪽이 각각 잠금을 푼 뒤 부르므로, 둘 중 늦은 쪽이 반드시 닫는다.
    /// </summary>
    private void CloseIfDisposed()
    {
        if (!_disposed || !_gate.Wait(0))
        {
            return;
        }

        try
        {
            CloseArchive();
        }
        finally
        {
            _gate.Release();
        }
    }

    /// <summary>압축 파일 안의 경로를 '/' 구분자로 맞춘다.</summary>
    private static string NormalizeKey(string key) => key.Replace('\\', '/');

    private List<ImageInfo> ReadEntries(CancellationToken cancellationToken)
    {
        ObjectDisposedException.ThrowIf(_disposed, this);
        EnsureOpen();

        var list = new List<ImageInfo>();
        _entries = new Dictionary<string, IArchiveEntry>(StringComparer.Ordinal);

        try
        {
            foreach (var entry in _archive!.Entries)
            {
                cancellationToken.ThrowIfCancellationRequested();
                if (entry.IsDirectory || string.IsNullOrEmpty(entry.Key))
                {
                    continue;
                }

                var key = NormalizeKey(entry.Key);
                var name = key[(key.LastIndexOf('/') + 1)..];

                // macOS 리소스 포크 등 숨김 항목 제외
                if (name.StartsWith("._", StringComparison.Ordinal) ||
                    key.StartsWith("__MACOSX/", StringComparison.OrdinalIgnoreCase) ||
                    !ImageFormatHelper.IsSupportedExtension(name))
                {
                    continue;
                }

                if (!_entries.TryAdd(key, entry))
                {
                    continue; // 중복 항목은 첫 번째만 사용
                }

                var supported = true;
                string? reason = null;
                if (entry.IsEncrypted)
                {
                    supported = false;
                    reason = "암호로 보호된 압축 파일 항목은 지원하지 않습니다.";
                }
                else if (entry.Size > _maxEntryBytes)
                {
                    supported = false;
                    reason = $"압축 파일 항목이 너무 큽니다 ({FileSizeHelper.Format(entry.Size)}).";
                }

                list.Add(new ImageInfo(
                    name,
                    ImageSourceType.Zip,
                    _archivePath,
                    key,
                    entry.Size,
                    entry.LastModifiedTime,
                    supported,
                    reason));
            }
        }
        catch (OperationCanceledException)
        {
            throw;
        }
        catch (Exception ex) when (ex is not ImageSourceException)
        {
            throw new ImageSourceException("압축 파일이 손상되었거나 지원하지 않는 형식입니다.", ex);
        }

        // 폴더 구조를 유지하도록 내부 전체 경로 기준으로 정렬
        list.Sort((a, b) => NaturalStringComparer.Instance.Compare(a.EntryPath, b.EntryPath));
        return list;
    }

    private void EnsureOpen()
    {
        if (_archive is not null)
        {
            return;
        }

        if (!File.Exists(_archivePath))
        {
            throw new ImageSourceException("압축 파일을 찾을 수 없습니다.");
        }

        try
        {
            _fileStream = new FileStream(_archivePath, FileMode.Open, FileAccess.Read, FileShare.Read | FileShare.Delete);

            // 파일명 인코딩: ZIP 은 UTF-8 표시가 없으면 OEM 코드 페이지(한국어 Windows 는 CP949)로 만든 경우가 많다.
            // TAR 은 보통 UTF-8, 7z · RAR 은 유니코드로 저장하므로 인코딩 설정이 필요 없다.
            var isZip = ZipArchive.IsZipFile(_fileStream, null, 65536);
            _fileStream.Position = 0;
            var options = new ReaderOptions
            {
                LeaveStreamOpen = true,
                ArchiveEncoding = new ArchiveEncoding
                {
                    Default = isZip ? Encoding.GetEncoding(CultureInfo.CurrentCulture.TextInfo.OEMCodePage) : Encoding.UTF8,
                },
            };
            _archive = ArchiveFactory.Open(_fileStream, options);
            _cache = new EntryCache(_archive.IsSolid ? _solidCacheBytes : Math.Min(_solidCacheBytes, ArchiveCacheBytes));
            if (_archive.IsSolid)
            {
                _sevenZip = SevenZipBlockReader.TryCreate(
                    _archive,
                    _fileStream,
                    e => string.IsNullOrEmpty(e.Key) ? null : NormalizeKey(e.Key));
            }
        }
        catch (UnauthorizedAccessException ex)
        {
            CloseArchive();
            throw new ImageSourceException("압축 파일에 접근할 권한이 없습니다.", ex);
        }
        catch (Exception ex) when (ex is CryptographicException)
        {
            CloseArchive();
            throw new ImageSourceException("암호로 보호된 압축 파일은 지원하지 않습니다.", ex);
        }
        catch (Exception ex)
        {
            CloseArchive();
            throw new ImageSourceException("압축 파일을 열 수 없습니다. 손상되었거나 지원하지 않는 형식입니다. (ZIP · 7z · RAR · TAR)", ex);
        }
    }

    public async Task<Stream> OpenImageAsync(ImageInfo image, CancellationToken cancellationToken)
    {
        if (image.EntryPath is null)
        {
            throw new ArgumentException("압축 파일 항목 경로가 없습니다.", nameof(image));
        }

        if (!image.IsSupported)
        {
            throw new ImageSourceException(image.UnsupportedReason ?? "지원하지 않는 항목입니다.");
        }

        using var linked = LinkWithDispose(cancellationToken);
        var ct = linked.Token;

        // 이미 푼 이미지는 잠금을 기다리지 않고 바로 돌려준다 (썸네일을 만드는 중에도 지금 볼 이미지가 기다리지 않게).
        if (_cache?.TryGet(image.EntryPath) is { } hit)
        {
            return new MemoryStream(hit, writable: false);
        }

        await _gate.WaitAsync(ct).ConfigureAwait(false);
        try
        {
            return await Task.Run<Stream>(() =>
            {
                ObjectDisposedException.ThrowIf(_disposed, this);
                if (_entries is null)
                {
                    ReadEntries(ct);
                }

                if (!_entries!.TryGetValue(image.EntryPath, out var entry))
                {
                    throw new ImageSourceException("압축 파일 항목을 찾을 수 없습니다.");
                }

                try
                {
                    if (_cache is { } cache)
                    {
                        if (_archive!.IsSolid)
                        {
                            return new MemoryStream(ReadSolid(image.EntryPath, entry, cache, ct), writable: false);
                        }

                        if (cache.TryGet(image.EntryPath) is { } cached)
                        {
                            return new MemoryStream(cached, writable: false);
                        }

                        // 캐시에 들어갈 크기면 풀어서 담는다 (아주 큰 항목은 아래처럼 담지 않고 바로 돌려준다).
                        if (entry.Size <= cache.Capacity)
                        {
                            using var compressed = entry.OpenEntryStream();
                            var data = ReadAll(compressed, entry.Size, _maxEntryBytes, ct);
                            cache.Add(image.EntryPath, data);
                            return new MemoryStream(data, writable: false);
                        }
                    }

                    using var source = entry.OpenEntryStream();
                    var memory = new MemoryStream(InitialCapacity(entry.Size, _maxEntryBytes));
                    CopyWithLimit(source, memory, _maxEntryBytes, ct);
                    memory.Position = 0;
                    return memory;
                }
                catch (OperationCanceledException)
                {
                    throw;
                }
                catch (ImageSourceException)
                {
                    throw;
                }
                catch (CryptographicException ex)
                {
                    throw new ImageSourceException("암호로 보호된 압축 파일 항목은 지원하지 않습니다.", ex);
                }
                catch (Exception ex)
                {
                    throw new ImageSourceException("압축 파일 항목을 읽을 수 없습니다. 손상되었을 수 있습니다.", ex);
                }
            }, ct).ConfigureAwait(false);
        }
        finally
        {
            ReleaseGate();
        }
    }

    /// <summary>
    /// 솔리드 압축의 항목을 읽는다: 캐시 → 7z 블록 리더(블록을 한 번만 풀며 지나가는 이미지를 캐시)
    /// → 항목 직접 열기 → 순차 리더(솔리드 RAR 처럼 직접 열 수 없는 형식).
    /// 직접 열기가 지원되지 않으면 그 압축 파일은 이후 계속 순차 리더로 읽는다.
    /// </summary>
    private byte[] ReadSolid(string key, IArchiveEntry entry, EntryCache cache, CancellationToken ct)
    {
        if (cache.TryGet(key) is { } cached)
        {
            return cached;
        }

        if (_sevenZip is { } sevenZip && sevenZip.Contains(key))
        {
            try
            {
                return sevenZip.Read(key, IsWantedImage, cache, (stream, size) => ReadAll(stream, size, _maxEntryBytes, ct), ct);
            }
            catch (Exception ex) when (ex is System.Reflection.TargetInvocationException or InvalidCastException or MemberAccessException or NullReferenceException)
            {
                // SharpCompress 내부 구조가 예상과 다르면 블록 리더를 끄고 항목 단위로 읽는다.
                _sevenZip.Dispose();
                _sevenZip = null;
            }
        }

        if (_solid is null)
        {
            try
            {
                using var source = entry.OpenEntryStream();
                var data = ReadAll(source, entry.Size, _maxEntryBytes, ct);
                cache.Add(key, data);
                return data;
            }
            catch (Exception ex) when (ex is InvalidOperationException or NotSupportedException or NotImplementedException)
            {
                _solid = new SolidReader(_archive!, cache);
            }
        }

        return _solid.Read(key, _entries!, _maxEntryBytes, ct);
    }

    /// <summary>목록에 있고 읽을 수 있는 이미지 항목인지 (블록을 지나가며 캐시에 담을 대상).</summary>
    private bool IsWantedImage(string key) =>
        _entries is not null && _entries.TryGetValue(key, out var entry) &&
        !entry.IsEncrypted && entry.Size <= _maxEntryBytes;

    /// <summary>헤더에 적힌 크기로 정하는 메모리 스트림 초기 크기 (최대 <see cref="MaxInitialCapacity"/>).</summary>
    internal static int InitialCapacity(long declaredSize, long maxEntryBytes) =>
        (int)Math.Clamp(declaredSize, 0, Math.Min(maxEntryBytes, MaxInitialCapacity));

    /// <summary>헤더의 크기 정보를 신뢰하지 않고 실제 읽은 바이트 수로 상한을 검증한다.</summary>
    private static void CopyWithLimit(Stream source, Stream destination, long limit, CancellationToken cancellationToken)
    {
        var buffer = new byte[81920];
        long total = 0;
        int read;
        while ((read = source.Read(buffer, 0, buffer.Length)) > 0)
        {
            cancellationToken.ThrowIfCancellationRequested();
            total += read;
            if (total > limit)
            {
                throw new ImageSourceException("압축 파일 항목의 압축 해제 크기가 허용 한도를 초과했습니다.");
            }

            destination.Write(buffer, 0, read);
        }
    }

    private static byte[] ReadAll(Stream source, long declaredSize, long limit, CancellationToken cancellationToken)
    {
        using var memory = new MemoryStream(InitialCapacity(declaredSize, limit));
        CopyWithLimit(source, memory, limit, cancellationToken);
        return memory.ToArray();
    }

    private void CloseArchive()
    {
        _solid?.Dispose();
        _solid = null;
        _sevenZip?.Dispose();
        _sevenZip = null;
        _cache?.Clear();
        _cache = null;
        _archive?.Dispose();
        _archive = null;
        _fileStream?.Dispose();
        _fileStream = null;
        _entries = null;
    }

    /// <summary>
    /// 아카이브를 닫는다. 창을 닫을 때 UI 스레드에서 불리므로 기다리지 않는다:
    /// 진행 중인 읽기(큰 항목 복사 등)는 취소하고, 읽는 중이면 그 읽기가 끝나면서 닫는다 (<see cref="ReleaseGate"/>).
    /// </summary>
    public void Dispose()
    {
        if (_disposed)
        {
            return;
        }

        _disposed = true;
        _disposeCts.Cancel();
        CloseIfDisposed();
    }

    /// <summary>테스트용: 아카이브 파일이 아직 열려 있는지.</summary>
    internal bool IsArchiveOpen => _fileStream is not null;

    /// <summary>
    /// 솔리드 압축용 순차 리더. 앞으로만 읽는 리더를 열어 두고, 지나가는 이미지 항목을 크기 제한 LRU 캐시에 담는다.
    /// 요청한 항목이 캐시에 있으면 바로, 아직 지나가지 않았으면 리더를 앞으로 옮겨서, 이미 지나갔는데 캐시에서 밀려났으면
    /// 처음부터 다시 읽어서 돌려준다. 호출은 <see cref="ArchiveImageSource"/> 의 잠금 안에서만 한다.
    /// </summary>
    private sealed class SolidReader(IArchive archive, EntryCache cache) : IDisposable
    {
        private readonly HashSet<string> _passed = new(StringComparer.Ordinal);
        private IReader? _reader;

        public int Restarts { get; private set; }

        public byte[] Read(string key, IReadOnlyDictionary<string, IArchiveEntry> images, long maxEntryBytes, CancellationToken ct)
        {
            if (cache.TryGet(key) is { } cached)
            {
                return cached;
            }

            // 이미 지나간 항목(캐시에서 밀려남)이거나 리더가 없으면 처음부터 다시 읽는다.
            if (_reader is null || _passed.Contains(key))
            {
                Restart();
            }

            if (Advance(key, images, maxEntryBytes, ct) is { } data)
            {
                return data;
            }

            // 끝까지 갔는데 없었다: 처음부터 한 번 더 찾는다 (리더 위치가 어긋난 경우 대비).
            Restart();
            return Advance(key, images, maxEntryBytes, ct)
                   ?? throw new ImageSourceException("압축 파일 항목을 찾을 수 없습니다.");
        }

        private void Restart()
        {
            _reader?.Dispose();
            _reader = archive.ExtractAllEntries();
            _passed.Clear();
            Restarts++;
        }

        /// <summary>리더를 앞으로 옮기며 이미지 항목을 캐시에 담는다. <paramref name="key"/> 를 만나면 그 내용을 돌려준다.</summary>
        private byte[]? Advance(string key, IReadOnlyDictionary<string, IArchiveEntry> images, long maxEntryBytes, CancellationToken ct)
        {
            while (_reader!.MoveToNextEntry())
            {
                ct.ThrowIfCancellationRequested();
                var entry = _reader.Entry;
                if (entry.IsDirectory || string.IsNullOrEmpty(entry.Key))
                {
                    continue;
                }

                var entryKey = NormalizeKey(entry.Key);
                _passed.Add(entryKey);

                // 목록에 있는 지원 이미지만 읽는다 (그 밖의 항목은 리더가 건너뛴다).
                if (!images.ContainsKey(entryKey) || entry.IsEncrypted || entry.Size > maxEntryBytes)
                {
                    continue;
                }

                using var stream = _reader.OpenEntryStream();
                var data = ReadAll(stream, entry.Size, maxEntryBytes, ct);
                cache.Add(entryKey, data);
                if (entryKey == key)
                {
                    return data;
                }
            }

            return null;
        }

        public void Dispose()
        {
            _reader?.Dispose();
            _reader = null;
        }
    }

    /// <summary>
    /// 푼 이미지 파일(압축된 이미지 바이트)의 크기 제한 LRU 캐시.
    /// 읽기(<see cref="TryGet"/>)는 압축 파일 잠금 밖에서도 하므로 자체 잠금으로 보호한다. 담긴 배열은 바꾸지 않는다.
    /// </summary>
    internal sealed class EntryCache(long capacityBytes)
    {
        private readonly Lock _lock = new();
        private readonly Dictionary<string, LinkedListNode<(string Key, byte[] Data)>> _items = new(StringComparer.Ordinal);
        private readonly LinkedList<(string Key, byte[] Data)> _lru = new();
        private long _bytes;

        public long Capacity => capacityBytes;

        public long Bytes
        {
            get
            {
                lock (_lock)
                {
                    return _bytes;
                }
            }
        }

        public int Count
        {
            get
            {
                lock (_lock)
                {
                    return _items.Count;
                }
            }
        }

        public byte[]? TryGet(string key)
        {
            lock (_lock)
            {
                if (!_items.TryGetValue(key, out var node))
                {
                    return null;
                }

                _lru.Remove(node);
                _lru.AddFirst(node);
                return node.Value.Data;
            }
        }

        /// <summary>담는다. 혼자서 용량을 넘는 항목은 담지 않고, 넘치면 가장 오래 쓰지 않은 항목부터 버린다.</summary>
        public void Add(string key, byte[] data)
        {
            lock (_lock)
            {
                if (_items.ContainsKey(key) || data.LongLength > capacityBytes)
                {
                    return;
                }

                _items[key] = _lru.AddFirst((key, data));
                _bytes += data.LongLength;
                while (_bytes > capacityBytes && _lru.Last is { } oldest)
                {
                    _lru.RemoveLast();
                    _items.Remove(oldest.Value.Key);
                    _bytes -= oldest.Value.Data.LongLength;
                }
            }
        }

        public void Clear()
        {
            lock (_lock)
            {
                _items.Clear();
                _lru.Clear();
                _bytes = 0;
            }
        }
    }

    /// <summary>테스트용: 항목을 직접 열 수 없는 솔리드 압축(솔리드 RAR)처럼 처음부터 순차 리더로 읽게 한다.</summary>
    internal void UseSequentialReaderForTests()
    {
        EnsureOpen();
        _sevenZip?.Dispose();
        _sevenZip = null;
        _cache ??= new EntryCache(_solidCacheBytes);
        _solid ??= new SolidReader(_archive!, _cache);
    }

    /// <summary>테스트용: 캐시에 담긴 이미지 수.</summary>
    internal int CachedEntries => _cache?.Count ?? 0;
}
