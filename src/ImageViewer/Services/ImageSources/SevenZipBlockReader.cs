using System.Collections;
using System.Reflection;
using SharpCompress.Archives;
using SharpCompress.Common;

namespace ImageViewer.Services.ImageSources;

/// <summary>
/// 솔리드 7z 블록을 처음부터 끝까지 한 번만 풀면서 파일을 차례로 꺼낸다.
///
/// 솔리드 7z 는 여러 파일을 한 덩어리(블록)로 압축하므로, 블록 중간의 파일을 읽으려면 그 앞을 모두 풀어야 한다.
/// SharpCompress 는 항목을 열 때마다(순차 리더도 마찬가지) 블록을 처음부터 다시 풀기 때문에,
/// 예를 들어 85 MB · 81장 LZMA 7z 의 썸네일을 모두 만드는 데 150초가 걸린다 (항목마다 0~3.4초).
/// 여기서는 블록마다 해제 스트림을 하나만 열어 두고 앞으로만 읽어, 블록 전체를 한 번만 푼다.
///
/// SharpCompress 가 공개하지 않는 7z 구조(ArchiveDatabase)를 리플렉션으로 쓴다.
/// 압축 해제 자체는 SharpCompress 의 코드(GetFolderStream)를 그대로 쓰므로 LZMA · LZMA2 · BCJ 등 모든 방식이 그대로 동작한다.
/// SharpCompress 버전이 바뀌어 구조가 달라지면 <see cref="TryCreate"/> 가 null 을 돌려주고, 호출하는 쪽은 항목 단위 읽기로 돌아간다.
/// 호출은 <see cref="ArchiveImageSource"/> 의 잠금 안에서만 한다.
/// </summary>
internal sealed class SevenZipBlockReader : IDisposable
{
    private const BindingFlags Members = BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.Instance;

    private readonly Stream _archiveStream;
    private readonly object _database;
    private readonly MethodInfo _getFolderStream;
    private readonly object? _passwordProvider;
    private readonly IList _folders;
    private readonly IList<int> _folderStartFileIndex;
    private readonly IList<int> _numUnpackStreams;
    private readonly IList _files;
    private readonly PropertyInfo _fileSize;
    private readonly PropertyInfo _fileHasStream;

    /// <summary>압축 파일 안 경로 → (블록 번호, 파일 번호).</summary>
    private readonly Dictionary<string, (int Folder, int File)> _locations = new(StringComparer.Ordinal);

    /// <summary>파일 번호 → 압축 파일 안 경로.</summary>
    private readonly Dictionary<int, string> _keysByFile = new();

    private Stream? _blockStream;
    private int _blockIndex = -1;
    private int _nextFile;
    private int _remainingStreams;

    private SevenZipBlockReader(
        Stream archiveStream,
        object database,
        MethodInfo getFolderStream,
        object? passwordProvider,
        IList folders,
        IList<int> folderStartFileIndex,
        IList<int> numUnpackStreams,
        IList files,
        PropertyInfo fileSize,
        PropertyInfo fileHasStream)
    {
        _archiveStream = archiveStream;
        _database = database;
        _getFolderStream = getFolderStream;
        _passwordProvider = passwordProvider;
        _folders = folders;
        _folderStartFileIndex = folderStartFileIndex;
        _numUnpackStreams = numUnpackStreams;
        _files = files;
        _fileSize = fileSize;
        _fileHasStream = fileHasStream;
    }

    /// <summary>블록을 처음부터 다시 푼 횟수 (테스트용).</summary>
    public int BlockRestarts { get; private set; }

    /// <summary>
    /// 7z 압축 파일이면 블록 리더를 만든다. 7z 가 아니거나, SharpCompress 내부 구조를 읽을 수 없으면 null.
    /// </summary>
    /// <param name="keyOf">항목 → 압축 파일 안 경로 (목록과 같은 정규화).</param>
    public static SevenZipBlockReader? TryCreate(IArchive archive, Stream archiveStream, Func<IArchiveEntry, string?> keyOf)
    {
        if (archive.Type != ArchiveType.SevenZip)
        {
            return null;
        }

        try
        {
            object? database = null;
            object? passwordProvider = null;
            var headers = new List<(object Header, string Key)>();
            foreach (var entry in archive.Entries)
            {
                if (entry.IsDirectory || keyOf(entry) is not { } key)
                {
                    continue;
                }

                var filePart = entry.GetType().GetProperty("FilePart", Members)?.GetValue(entry);
                var header = filePart?.GetType().GetProperty("Header", Members)?.GetValue(filePart);
                database ??= filePart?.GetType().GetField("_database", Members)?.GetValue(filePart);
                if (header is null)
                {
                    return null;
                }

                headers.Add((header, key));
            }

            if (database is null)
            {
                return null;
            }

            var dbType = database.GetType();
            passwordProvider = dbType.GetProperty("PasswordProvider", Members)?.GetValue(database);
            var getFolderStream = dbType.GetMethod("GetFolderStream", Members);
            if (getFolderStream is null ||
                dbType.GetField("_folders", Members)?.GetValue(database) is not IList folders ||
                dbType.GetField("_folderStartFileIndex", Members)?.GetValue(database) is not IList<int> folderStart ||
                dbType.GetField("_numUnpackStreamsVector", Members)?.GetValue(database) is not IList<int> numStreams ||
                dbType.GetField("_files", Members)?.GetValue(database) is not IList files ||
                files.Count == 0)
            {
                return null;
            }

            var fileType = files[0]!.GetType();
            if (fileType.GetProperty("Size", Members) is not { } size ||
                fileType.GetProperty("HasStream", Members) is not { } hasStream ||
                folderStart.Count != folders.Count || numStreams.Count != folders.Count)
            {
                return null;
            }

            var reader = new SevenZipBlockReader(
                archiveStream, database, getFolderStream, passwordProvider, folders, folderStart, numStreams, files, size, hasStream);

            // 파일 번호와 블록 번호를 정한다 (블록마다 시작 파일부터 스트림이 있는 파일을 차례로 센다).
            var fileIndexOf = new Dictionary<object, int>(ReferenceEqualityComparer.Instance);
            for (var i = 0; i < files.Count; i++)
            {
                fileIndexOf[files[i]!] = i;
            }

            var folderOfFile = new Dictionary<int, int>();
            for (var folder = 0; folder < folders.Count; folder++)
            {
                var index = folderStart[folder];
                for (var counted = 0; counted < numStreams[folder] && index < files.Count; index++)
                {
                    if ((bool)hasStream.GetValue(files[index])!)
                    {
                        folderOfFile[index] = folder;
                        counted++;
                    }
                }
            }

            foreach (var (header, key) in headers)
            {
                if (fileIndexOf.TryGetValue(header, out var fileIndex) && folderOfFile.TryGetValue(fileIndex, out var folder))
                {
                    reader._locations.TryAdd(key, (folder, fileIndex));
                    reader._keysByFile[fileIndex] = key;
                }
            }

            return reader;
        }
        catch (Exception ex) when (ex is TargetException or ArgumentException or InvalidCastException or MemberAccessException or NullReferenceException)
        {
            return null;
        }
    }

    /// <summary>이 항목을 블록 리더로 읽을 수 있는지 (블록에 들어 있는 파일인지).</summary>
    public bool Contains(string key) => _locations.ContainsKey(key);

    /// <summary>
    /// <paramref name="key"/> 의 내용을 돌려준다. 블록을 앞으로 읽으며 지나가는 이미지(<paramref name="wanted"/>)는
    /// <paramref name="cache"/> 에 담는다. 이미 지나간 파일이면 그 블록을 처음부터 다시 연다.
    /// </summary>
    public byte[] Read(
        string key,
        Func<string, bool> wanted,
        ArchiveImageSource.EntryCache cache,
        Func<Stream, long, byte[]> readAll,
        CancellationToken ct)
    {
        if (!_locations.TryGetValue(key, out var location))
        {
            throw new ImageSourceException("압축 파일 항목을 찾을 수 없습니다.");
        }

        if (_blockStream is null || _blockIndex != location.Folder || _nextFile > location.File)
        {
            OpenBlock(location.Folder);
        }

        byte[]? result = null;
        while (_remainingStreams > 0 && _nextFile < _files.Count && _nextFile <= location.File)
        {
            ct.ThrowIfCancellationRequested();
            var fileIndex = _nextFile++;
            var file = _files[fileIndex]!;
            if (!(bool)_fileHasStream.GetValue(file)!)
            {
                continue; // 빈 파일 · 폴더는 블록에 데이터가 없다
            }

            _remainingStreams--;
            var size = (long)_fileSize.GetValue(file)!;
            if (_keysByFile.TryGetValue(fileIndex, out var fileKey) && (fileKey == key || wanted(fileKey)))
            {
                var data = readAll(new BoundedStream(_blockStream!, size), size);
                cache.Add(fileKey, data);
                if (fileKey == key)
                {
                    result = data;
                }
            }
            else
            {
                Skip(_blockStream!, size, ct);
            }
        }

        return result ?? throw new ImageSourceException("압축 파일 항목을 읽을 수 없습니다. 손상되었을 수 있습니다.");
    }

    private void OpenBlock(int folder)
    {
        _blockStream?.Dispose();
        _blockStream = (Stream)_getFolderStream.Invoke(_database, [_archiveStream, _folders[folder], _passwordProvider])!;
        _blockIndex = folder;
        _nextFile = _folderStartFileIndex[folder];
        _remainingStreams = _numUnpackStreams[folder];
        BlockRestarts++;
    }

    private static void Skip(Stream stream, long size, CancellationToken ct)
    {
        var buffer = new byte[81920];
        while (size > 0)
        {
            ct.ThrowIfCancellationRequested();
            var read = stream.Read(buffer, 0, (int)Math.Min(buffer.Length, size));
            if (read <= 0)
            {
                throw new ImageSourceException("압축 파일이 손상되었습니다. (블록이 예상보다 짧음)");
            }

            size -= read;
        }
    }

    public void Dispose()
    {
        _blockStream?.Dispose();
        _blockStream = null;
    }

    /// <summary>블록 스트림에서 한 파일 크기만큼만 읽게 하는 창 (닫아도 블록 스트림은 닫지 않는다).</summary>
    private sealed class BoundedStream(Stream inner, long length) : Stream
    {
        private readonly long _length = length;
        private long _remaining = length;

        public override int Read(byte[] buffer, int offset, int count)
        {
            if (_remaining <= 0)
            {
                return 0;
            }

            var read = inner.Read(buffer, offset, (int)Math.Min(count, _remaining));
            if (read <= 0)
            {
                throw new ImageSourceException("압축 파일이 손상되었습니다. (블록이 예상보다 짧음)");
            }

            _remaining -= read;
            return read;
        }

        public override bool CanRead => true;
        public override bool CanSeek => false;
        public override bool CanWrite => false;
        public override long Length => _length;
        public override long Position { get => _length - _remaining; set => throw new NotSupportedException(); }
        public override void Flush() { }
        public override long Seek(long offset, SeekOrigin origin) => throw new NotSupportedException();
        public override void SetLength(long value) => throw new NotSupportedException();
        public override void Write(byte[] buffer, int offset, int count) => throw new NotSupportedException();
    }
}
