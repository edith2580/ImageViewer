using System.Text;
using ImageViewer.Services;
using ImageViewer.Services.ImageSources;
using SharpCompress.Archives.Tar;
using SharpCompress.Common;
using SharpCompress.Writers;
using SharpCompress.Writers.Tar;

namespace ImageViewer.IntegrationTests;

/// <summary>ZIP 이외의 압축 파일(7z · TAR, 솔리드 압축)을 이미지 소스로 여는지.</summary>
public class ArchiveSourceTests
{
    /// <summary>
    /// Bandizip 으로 만든 솔리드 7z (코드로는 7z 를 만들 수 없다).
    /// 01.png(11px) · 02.png(12px) · sub/03.png(13px) · 한글 이미지.png(14px) · 10.png(15px) · readme.txt
    /// </summary>
    private static string SevenZipFixture => Path.Combine(AppContext.BaseDirectory, "TestData", "images.7z");

    private static readonly Dictionary<string, uint> ExpectedWidths = new(StringComparer.Ordinal)
    {
        ["01.png"] = 11,
        ["02.png"] = 12,
        ["sub/03.png"] = 13,
        ["한글 이미지.png"] = 14,
        ["10.png"] = 15,
    };

    private static uint DecodeWidth(Stream stream, string name)
    {
        var result = ImageLoaderService.Decode(stream, 150_000_000, null, name);
        using (result.Image)
        {
            return result.Image.Width;
        }
    }

    [Fact]
    public async Task Solid_7z_lists_images_in_natural_order_and_decodes_them()
    {
        using var source = new ArchiveImageSource(SevenZipFixture);
        var images = await source.GetImagesAsync(CancellationToken.None);

        Assert.Equal((ArchiveType.SevenZip, true), source.ArchiveKind);
        Assert.Equal(["01.png", "02.png", "10.png", "sub/03.png", "한글 이미지.png"], images.Select(i => i.EntryPath));
        Assert.DoesNotContain(images, i => i.Name == "readme.txt");

        // 순서를 섞어 읽어도 각 이미지가 맞게 나온다.
        foreach (var image in images.Reverse())
        {
            await using var stream = await source.OpenImageAsync(image, CancellationToken.None);
            Assert.Equal(ExpectedWidths[image.EntryPath!], DecodeWidth(stream, image.Name));
        }

        // 솔리드 압축은 푼 이미지를 캐시해 썸네일 · 미리 읽기가 다시 풀지 않게 한다.
        Assert.Equal(5, source.CachedEntries);

        // 7z 블록은 한 번만 푼다 (항목마다 처음부터 다시 풀지 않는다).
        Assert.Equal((true, 1), source.SevenZipBlocks);
    }

    [Fact]
    public async Task Seven_zip_block_is_read_forward_once_and_restarted_only_for_evicted_entries()
    {
        // 캐시를 1 바이트로 두어 지나간 항목이 남지 않게 한다.
        using var source = new ArchiveImageSource(SevenZipFixture, solidCacheBytes: 1);
        var images = await source.GetImagesAsync(CancellationToken.None);

        // 블록 안의 순서대로 앞으로 읽으면 블록을 한 번만 연다.
        foreach (var key in new[] { "01.png", "02.png", "sub/03.png", "10.png", "한글 이미지.png" })
        {
            var image = images.Single(i => i.EntryPath == key);
            await using var stream = await source.OpenImageAsync(image, CancellationToken.None);
            Assert.Equal(ExpectedWidths[key], DecodeWidth(stream, image.Name));
        }

        Assert.Equal((true, 1), source.SevenZipBlocks);

        // 이미 지나갔고 캐시에도 없는 항목만 블록을 처음부터 다시 연다.
        await using (var again = await source.OpenImageAsync(images.Single(i => i.EntryPath == "02.png"), CancellationToken.None))
        {
            Assert.Equal(12u, DecodeWidth(again, "02.png"));
        }

        Assert.Equal((true, 2), source.SevenZipBlocks);
    }

    [Fact]
    public async Task Zip_entries_are_inflated_once_and_served_from_the_cache()
    {
        using var temp = new TempFolder();
        var path = temp.File("book.zip");
        using (var zip = System.IO.Compression.ZipFile.Open(path, System.IO.Compression.ZipArchiveMode.Create))
        {
            foreach (var (name, width) in new[] { ("a.png", 31u), ("b.png", 32u) })
            {
                using var s = zip.CreateEntry(name).Open();
                s.Write(TestImages.Png(width, 5));
            }
        }

        using var source = new ArchiveImageSource(path);
        var images = await source.GetImagesAsync(CancellationToken.None);
        Assert.Equal((ArchiveType.Zip, false), source.ArchiveKind);

        for (var round = 0; round < 2; round++)
        {
            foreach (var image in images)
            {
                await using var stream = await source.OpenImageAsync(image, CancellationToken.None);
                Assert.Equal(image.Name == "a.png" ? 31u : 32u, DecodeWidth(stream, image.Name));
            }
        }

        Assert.Equal(2, source.CachedEntries);
        Assert.Equal((false, 0), source.SevenZipBlocks);
    }

    [Fact]
    public async Task Sequential_reader_used_for_solid_rar_reads_forward_once_and_restarts_only_when_needed()
    {
        // 솔리드 RAR 은 항목을 하나씩 열 수 없어 순차 리더로 읽는다. 같은 코드를 7z 로 검사한다.
        // 캐시를 1 바이트로 두어 지나간 항목이 남지 않게 한다.
        using var source = new ArchiveImageSource(SevenZipFixture, solidCacheBytes: 1);
        var images = await source.GetImagesAsync(CancellationToken.None);
        source.UseSequentialReaderForTests();

        // 압축 파일 안의 순서대로 앞으로 읽으면 한 번만 푼다.
        var archiveOrder = new[] { "01.png", "02.png", "sub/03.png", "10.png", "한글 이미지.png" };
        foreach (var key in archiveOrder)
        {
            var image = images.Single(i => i.EntryPath == key);
            await using var stream = await source.OpenImageAsync(image, CancellationToken.None);
            Assert.Equal(ExpectedWidths[key], DecodeWidth(stream, image.Name));
        }

        Assert.Equal(1, source.SolidRestarts);

        // 이미 지나갔고 캐시에도 없는 항목은 처음부터 다시 읽는다.
        await using (var again = await source.OpenImageAsync(images.Single(i => i.EntryPath == "02.png"), CancellationToken.None))
        {
            Assert.Equal(12u, DecodeWidth(again, "02.png"));
        }

        Assert.Equal(2, source.SolidRestarts);
    }

    [Fact]
    public async Task Tar_with_utf8_names_is_read()
    {
        using var temp = new TempFolder();
        var path = temp.File("comic.cbt");
        using (var archive = TarArchive.Create())
        {
            void Add(string key, byte[] data) =>
                archive.AddEntry(key, new MemoryStream(data), closeStream: true, size: data.Length);

            Add("페이지 01.png", TestImages.Png(21, 9));
            Add("페이지 02.png", TestImages.Png(22, 9));
            Add("notes.txt", Encoding.UTF8.GetBytes("x"));
            using var file = File.Create(path);
            archive.SaveTo(file, new TarWriterOptions(CompressionType.None, finalizeArchiveOnClose: true)
            {
                ArchiveEncoding = new ArchiveEncoding { Default = Encoding.UTF8 },
            });
        }

        using var source = new ArchiveImageSource(path);
        var images = await source.GetImagesAsync(CancellationToken.None);

        Assert.Equal(ArchiveType.Tar, source.ArchiveKind?.Type);
        Assert.Equal(["페이지 01.png", "페이지 02.png"], images.Select(i => i.Name));
        await using var stream = await source.OpenImageAsync(images[1], CancellationToken.None);
        Assert.Equal(22u, DecodeWidth(stream, images[1].Name));
    }

    [Theory]
    [InlineData("book.7z")]
    [InlineData("book.CB7")]
    [InlineData("book.cbr")]
    [InlineData("book.rar")]
    [InlineData("book.tar")]
    [InlineData("book.cbt")]
    public void Factory_opens_every_archive_extension_as_an_archive(string fileName)
    {
        using var temp = new TempFolder();
        var path = temp.File(fileName);
        File.Copy(SevenZipFixture, path); // 형식은 확장자가 아니라 내용으로 판별한다

        var factory = new ImageSourceFactory(new SettingsService(settingsPath: temp.File("s.json")));
        using var source = factory.Create(path).Source;
        Assert.IsType<ArchiveImageSource>(source);
    }

    [Fact]
    public async Task Loader_shows_an_image_from_a_7z_archive()
    {
        using var temp = new TempFolder();
        var settings = new SettingsService(settingsPath: temp.File("s.json"));
        settings.Load();
        using var source = new ArchiveImageSource(SevenZipFixture);
        var image = (await source.GetImagesAsync(CancellationToken.None)).Single(i => i.Name == "한글 이미지.png");
        using var loader = new ImageLoaderService(settings);

        var decoded = await loader.LoadAsync(source, image, CancellationToken.None);
        Assert.Equal(14u, decoded.OriginalWidth);
        decoded.Release();
    }

    [Fact]
    public async Task Unsupported_file_with_an_archive_extension_reports_a_clear_error()
    {
        using var temp = new TempFolder();
        var path = temp.File("broken.rar");
        File.WriteAllText(path, "this is not an archive");

        using var source = new ArchiveImageSource(path);
        var ex = await Assert.ThrowsAsync<ImageSourceException>(() => source.GetImagesAsync(CancellationToken.None));
        Assert.Contains("압축 파일을 열 수 없습니다", ex.Message);
    }

    [Fact]
    public void Entry_cache_keeps_recent_entries_within_its_size()
    {
        var cache = new ArchiveImageSource.EntryCache(10);
        cache.Add("a", new byte[4]);
        cache.Add("b", new byte[4]);
        Assert.NotNull(cache.TryGet("a"));   // a 를 최근에 썼다
        cache.Add("c", new byte[4]);         // 넘치면 가장 오래 쓰지 않은 b 를 버린다
        Assert.Null(cache.TryGet("b"));
        Assert.NotNull(cache.TryGet("a"));
        Assert.NotNull(cache.TryGet("c"));
        Assert.Equal(8, cache.Bytes);

        cache.Add("huge", new byte[11]);     // 혼자서 용량을 넘는 항목은 담지 않는다
        Assert.Null(cache.TryGet("huge"));
    }
}
