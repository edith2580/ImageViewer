using ImageMagick;
using ImageViewer.Models;
using ImageViewer.Services;
using ImageViewer.Services.Color;
using ImageViewer.Services.ImageSources;

namespace ImageViewer.IntegrationTests;

/// <summary>
/// 화면 색 관리: 이미지를 모니터 색 공간(광색역 포함)으로 변환하는지.
/// 기준값: sRGB 빨강(255,0,0) = Display P3 (234,51,35), Adobe RGB (219,0,0).
/// </summary>
public class ColorManagementTests
{
    private static (int R, int G, int B) Pixel(IMagickImage<byte> image, int x = 0, int y = 0)
    {
        using var pixels = image.GetPixels();
        var p = pixels.GetPixel(x, y);
        return (p.GetChannel(0), p.GetChannel(1), p.GetChannel(2));
    }

    private static void AssertNear((int R, int G, int B) expected, (int R, int G, int B) actual, int tolerance = 2)
    {
        Assert.True(
            Math.Abs(expected.R - actual.R) <= tolerance &&
            Math.Abs(expected.G - actual.G) <= tolerance &&
            Math.Abs(expected.B - actual.B) <= tolerance,
            $"예상 {expected}, 실제 {actual}");
    }

    private static MagickImage Solid(byte r, byte g, byte b, uint size = 8) => new(new MagickColor(r, g, b), size, size);

    [Fact]
    public void Display_p3_profile_is_a_valid_rgb_icc()
    {
        var p3 = OutputColorProfile.DisplayP3;
        Assert.NotNull(p3.Icc);
        Assert.Equal(ColorSpace.sRGB, p3.MagickProfile!.ColorSpace); // RGB 프로필
        Assert.False(p3.SkiaColorSpace.IsSrgb);
        Assert.True(p3.SkiaMatchesIcc);
        Assert.NotEqual(OutputColorProfile.Srgb.Key, p3.Key);
    }

    [Theory]
    [InlineData(ColorManagementMode.DisplayP3, 234, 51, 35)]
    [InlineData(ColorManagementMode.AdobeRgb, 219, 0, 0)]
    [InlineData(ColorManagementMode.Srgb, 255, 0, 0)]
    public void Untagged_srgb_is_converted_to_the_output_space(ColorManagementMode mode, int r, int g, int b)
    {
        var (output, _) = ColorManagementService.Resolve(mode, DisplayColorInfo.Unknown);
        using var image = Solid(255, 0, 0);
        var source = ImageLoaderService.NormalizeColor(image, output);

        Assert.Null(source); // 프로필 없음 = sRGB 로 간주
        AssertNear((r, g, b), Pixel(image));
    }

    [Fact]
    public void Neutral_gray_stays_neutral_in_display_p3()
    {
        using var image = Solid(128, 128, 128);
        image.ColorType = ColorType.TrueColor;
        ImageLoaderService.NormalizeColor(image, OutputColorProfile.DisplayP3);
        AssertNear((128, 128, 128), Pixel(image));
    }

    [Fact]
    public void Wide_gamut_photo_keeps_its_colors_on_a_wide_gamut_output()
    {
        // Display P3 프로필이 든 "P3 의 가장 진한 빨강" 사진 (아이폰 사진과 같은 경우)
        using var tagged = Solid(255, 0, 0);
        tagged.SetProfile(new ColorProfile(OutputColorProfile.DisplayP3.Icc!));
        var bytes = tagged.ToByteArray(MagickFormat.Png);

        // 광색역 출력: 그대로 P3 빨강
        using (var onP3 = new MagickImage(bytes))
        {
            var source = ImageLoaderService.NormalizeColor(onP3, OutputColorProfile.DisplayP3);
            Assert.NotNull(source);
            AssertNear((255, 0, 0), Pixel(onP3));
        }

        // sRGB 출력: sRGB 범위로 줄어든다 (빨강 끝에 맞춰지고 다른 채널은 0 근처)
        using var onSrgb = new MagickImage(bytes);
        ImageLoaderService.NormalizeColor(onSrgb, OutputColorProfile.Srgb);
        var (r, g, b) = Pixel(onSrgb);
        Assert.True(r >= 250 && g <= 10 && b <= 10, $"{(r, g, b)}");

        // 같은 사진의 중간 빨강은 sRGB 에서 P3 보다 강한 값으로 바뀐다 (색역 차이)
        using var mid = Solid(200, 50, 50);
        mid.SetProfile(new ColorProfile(OutputColorProfile.DisplayP3.Icc!));
        ImageLoaderService.NormalizeColor(mid, OutputColorProfile.Srgb);
        Assert.True(Pixel(mid).R > 200);
    }

    [Fact]
    public void Auto_follows_the_monitor_profile_unless_the_os_manages_color()
    {
        var adobe = ColorProfiles.AdobeRGB1998.ToByteArray();
        var srgb = ColorProfiles.SRGB.ToByteArray();

        var (wide, status) = ColorManagementService.Resolve(ColorManagementMode.Auto, new DisplayColorInfo(adobe, "Monitor.icm", null));
        Assert.False(wide.IsSrgb);
        Assert.Contains("모니터 프로필", status);

        var (managed, managedStatus) = ColorManagementService.Resolve(ColorManagementMode.Auto, new DisplayColorInfo(adobe, "Monitor.icm", "Windows 자동 색 관리"));
        Assert.True(managed.IsSrgb);
        Assert.Equal("sRGB (Windows 자동 색 관리 켜짐)", managedStatus);

        Assert.True(ColorManagementService.Resolve(ColorManagementMode.Auto, new DisplayColorInfo(srgb, "sRGB Color Space Profile.icm", null)).Profile.IsSrgb);
        Assert.True(ColorManagementService.Resolve(ColorManagementMode.Auto, DisplayColorInfo.Unknown).Profile.IsSrgb);
        Assert.True(ColorManagementService.Resolve(ColorManagementMode.Auto, new DisplayColorInfo([1, 2, 3], "broken.icm", null)).Profile.IsSrgb);

        // 직접 고른 방식은 모니터 정보와 관계없다
        Assert.Equal(OutputColorProfile.DisplayP3.Key,
            ColorManagementService.Resolve(ColorManagementMode.DisplayP3, new DisplayColorInfo(null, null, "Windows HDR")).Profile.Key);
    }

    [Fact]
    public void Changed_is_raised_only_when_the_output_changes()
    {
        var service = new ColorManagementService();
        var changes = 0;
        service.Changed += () => changes++;

        service.SetMode(ColorManagementMode.Auto);
        service.SetDisplay(DisplayColorInfo.Unknown);
        Assert.Equal(0, changes); // 계속 sRGB

        var adobe = ColorProfiles.AdobeRGB1998.ToByteArray();
        service.SetDisplay(new DisplayColorInfo(adobe, "Monitor.icm", null));
        Assert.Equal(1, changes);
        service.SetDisplay(new DisplayColorInfo((byte[])adobe.Clone(), "Monitor.icm", null)); // 같은 모니터
        Assert.Equal(1, changes);

        service.SetMode(ColorManagementMode.Srgb);
        Assert.Equal(2, changes);
        Assert.True(service.Current.IsSrgb);
    }

    [Theory]
    [InlineData(0b0000u, false)]
    [InlineData(0b0001u, false)]  // 지원만 함
    [InlineData(0b0101u, false)]  // 지원 + 광색역 강제지만 꺼져 있음 (이 PC 의 실제 값)
    [InlineData(0b0011u, true)]
    [InlineData(0b0111u, true)]
    public void Windows_manages_color_only_when_advanced_color_is_on(uint value, bool managed) =>
        Assert.Equal(managed, DisplayColorReader.Windows.DescribeAdvancedColor(value) is not null);

    [Theory]
    [InlineData(0b01u, 1, null)]                       // 작동 중이 아님
    [InlineData(0b11u, 0, null)]                       // SDR
    [InlineData(0b11u, 1, "Windows 자동 색 관리")]
    [InlineData(0b11u, 2, "Windows HDR")]
    public void Windows_11_color_mode_is_described(uint value, int mode, string? expected) =>
        Assert.Equal(expected, DisplayColorReader.Windows.DescribeAdvancedColor2(value, mode));

    [Fact]
    public async Task Loader_caches_each_output_space_separately()
    {
        using var temp = new TempFolder();
        using (var red = Solid(255, 0, 0, 16))
        {
            red.Write(temp.File("red.png"));
        }

        var settings = new SettingsService(settingsPath: temp.File("s.json"));
        settings.Load();
        var color = new ColorManagementService();
        using var folder = new FolderImageSource(temp.Path);
        var info = (await folder.GetImagesAsync(CancellationToken.None)).Single();
        using var loader = new ImageLoaderService(settings, color: color);

        color.SetMode(ColorManagementMode.DisplayP3);
        var p3 = await loader.LoadAsync(folder, info, CancellationToken.None);
        Assert.Equal("Display P3", p3.Output.Name);
        AssertNear((234, 51, 35), Pixel(p3.CloneImage()!));

        color.SetMode(ColorManagementMode.Srgb);
        var srgb = await loader.LoadAsync(folder, info, CancellationToken.None);
        Assert.NotSame(p3, srgb);
        Assert.NotEqual(p3.Key, srgb.Key); // 렌더링 캐시도 나뉜다
        AssertNear((255, 0, 0), Pixel(srgb.CloneImage()!));

        p3.Release();
        srgb.Release();
    }

    [Fact]
    public async Task Info_panel_shows_the_current_output_profile()
    {
        using var temp = new TempFolder();
        using (var tagged = Solid(200, 50, 50, 16))
        {
            tagged.SetProfile(new ColorProfile(OutputColorProfile.DisplayP3.Icc!));
            tagged.Write(temp.File("p3.png"));
        }

        var settings = new SettingsService(settingsPath: temp.File("s.json"));
        settings.Load();
        var color = new ColorManagementService();
        color.SetMode(ColorManagementMode.DisplayP3);
        using var folder = new FolderImageSource(temp.Path);
        var info = (await folder.GetImagesAsync(CancellationToken.None)).Single();
        using var loader = new ImageLoaderService(settings, color: color);
        var decoded = await loader.LoadAsync(folder, info, CancellationToken.None);

        var panel = ImageViewer.ViewModels.MainViewModel.BuildInfoItems(
            info, decoded, ImageTransform.Identity,
            new ImageViewer.ViewModels.MainViewModel.ColorPanelInfo(
                ImageViewer.ViewModels.MainViewModel.ColorModeName(color.Mode), color.StatusText));

        var header = panel.ToList().FindIndex(i => i.IsHeader && i.Label == "색 관리");
        Assert.True(header >= 0);
        var values = panel.Skip(header + 1).TakeWhile(i => !i.IsHeader).ToDictionary(i => i.Label, i => i.Value);
        Assert.Equal("Display P3 모니터로 간주", values["방식"]);
        Assert.Equal("Display P3 (직접 선택)", values["출력 프로필"]);
        Assert.NotEqual("없음 (sRGB로 간주)", values["이미지 프로필"]); // 파일에 든 P3 프로필

        // 색 관리 정보 없이 부르면 디코딩한 출력 색 공간 이름을 쓴다
        var plain = ImageViewer.ViewModels.MainViewModel.BuildInfoItems(info, decoded, ImageTransform.Identity);
        Assert.Contains(plain, i => i.Label == "출력 프로필" && i.Value == "Display P3");
        decoded.Release();
    }

    [Fact]
    public void Animation_frames_are_decoded_into_the_output_space()
    {
        using var collection = new MagickImageCollection();
        // 같은 프레임은 인코더가 합쳐 버리므로 첫 프레임(빨강) 뒤에 다른 색을 둔다.
        foreach (var color in new[] { new MagickColor(255, 0, 0), new MagickColor(0, 0, 255), new MagickColor(0, 255, 0) })
        {
            collection.Add(new MagickImage(color, 20, 10) { AnimationDelay = 4 });
        }

        var webp = collection.ToByteArray(MagickFormat.WebP);
        var animation = AnimationSource.TryCreate(webp, "WEBP", OutputColorProfile.DisplayP3)!;
        Assert.Null(animation.SourceColorProfile);
        using var first = animation.DecodeFirstFrame();

        // WebP 손실 압축 오차를 감안해 허용 범위를 넓힌다
        AssertNear((234, 51, 35), Pixel(first, 5, 5), tolerance: 6);
    }
}
