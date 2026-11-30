using System.Buffers.Binary;
using System.IO.Compression;
using System.Security.Cryptography;
using System.Text;
using ImageMagick;
using SkiaSharp;

namespace ImageViewer.Services.Color;

/// <summary>
/// 화면에 내보낼 색 공간. 이미지는 디코딩할 때 이 프로필로 변환된다.
/// 앱이 그리는 픽셀 값은 운영체제가 색을 맞추지 않고 모니터에 그대로 전달되므로(Avalonia 는 색 공간을 지정하지 않는다),
/// 모니터의 색역에 맞는 프로필로 변환해야 sRGB 이미지가 과포화되지 않고 광색역 사진(Display P3 등)이 제 색으로 보인다.
/// </summary>
public sealed class OutputColorProfile
{
    private readonly Lazy<ColorProfile?> _magick;
    private readonly Lazy<SKColorSpace> _skia;

    private OutputColorProfile(string name, byte[]? icc, string key)
    {
        Name = name;
        Icc = icc;
        Key = key;
        _magick = new Lazy<ColorProfile?>(() => Icc is null ? null : new ColorProfile(Icc));
        _skia = new Lazy<SKColorSpace>(() =>
            (Icc is null ? null : SKColorSpace.CreateIcc(Icc)) ?? SKColorSpace.CreateSrgb());
    }

    /// <summary>표시 이름 (예: "sRGB", "Display P3", 모니터 프로필 설명).</summary>
    public string Name { get; }

    /// <summary>ICC 프로필 데이터. sRGB 는 null (변환하지 않는 기본값).</summary>
    public byte[]? Icc { get; }

    /// <summary>캐시 키 (프로필이 같으면 같다).</summary>
    public string Key { get; }

    public bool IsSrgb => Icc is null;

    /// <summary>ImageMagick 변환용 프로필. sRGB 면 null.</summary>
    public ColorProfile? MagickProfile => _magick.Value;

    /// <summary>
    /// SkiaSharp(애니메이션) 디코딩 대상 색 공간.
    /// 행렬 · 곡선형이 아닌 모니터 프로필(LUT 기반)은 Skia 가 읽지 못해 sRGB 로 대신한다 (<see cref="SkiaMatchesIcc"/>).
    /// </summary>
    public SKColorSpace SkiaColorSpace => _skia.Value;

    public bool SkiaMatchesIcc => Icc is null || !SkiaColorSpace.IsSrgb;

    public static OutputColorProfile Srgb { get; } = new("sRGB", null, "srgb");

    private static readonly Lazy<OutputColorProfile> DisplayP3Lazy = new(() =>
        new OutputColorProfile("Display P3", CreateSkiaIcc(SKColorSpaceXyz.DisplayP3, SKColorSpaceTransferFn.Srgb), "display-p3"));

    private static readonly Lazy<OutputColorProfile> AdobeRgbLazy = new(() =>
        new OutputColorProfile("Adobe RGB (1998)", ColorProfiles.AdobeRGB1998.ToByteArray(), "adobe-rgb"));

    /// <summary>Display P3 (Apple 기기 · 최신 노트북의 광색역, sRGB 곡선).</summary>
    public static OutputColorProfile DisplayP3 => DisplayP3Lazy.Value;

    /// <summary>Adobe RGB (1998).</summary>
    public static OutputColorProfile AdobeRgb => AdobeRgbLazy.Value;

    /// <summary>
    /// 모니터 ICC 프로필. RGB 디스플레이 프로필이 아니거나 읽을 수 없으면 null.
    /// </summary>
    public static OutputColorProfile? FromIcc(byte[] icc, string fallbackName)
    {
        try
        {
            var profile = new ColorProfile(icc);
            if (profile.ColorSpace != ColorSpace.sRGB) // ImageMagick 은 'RGB ' 데이터 색 공간을 sRGB 로 표시한다
            {
                return null;
            }

            var name = string.IsNullOrWhiteSpace(profile.Description) ? fallbackName : profile.Description.Trim();
            var hash = Convert.ToHexStringLower(SHA256.HashData(icc))[..16];
            return new OutputColorProfile(name, icc, "icc:" + hash);
        }
        catch (Exception ex) when (ex is MagickException or ArgumentException)
        {
            return null;
        }
    }

    /// <summary>
    /// sRGB 와 사실상 같은 프로필인지 (Windows 기본 "sRGB IEC61966-2.1" 등).
    /// 이런 모니터 프로필로는 변환할 필요가 없다.
    /// </summary>
    internal static bool LooksLikeSrgb(string? description, string? fileName = null) =>
        (description?.Contains("sRGB", StringComparison.OrdinalIgnoreCase) ?? false) ||
        (Path.GetFileName(fileName)?.StartsWith("sRGB", StringComparison.OrdinalIgnoreCase) ?? false);

    public override string ToString() => Name;

    /// <summary>
    /// Skia 로 색 공간 ICC 프로필을 만든다: 그 색 공간을 지정해 1×1 PNG 를 인코딩하면 Skia 가 ICC 를 써 넣는다(iCCP).
    /// </summary>
    internal static byte[] CreateSkiaIcc(SKColorSpaceXyz gamut, SKColorSpaceTransferFn transfer)
    {
        using var colorSpace = SKColorSpace.CreateRgb(transfer, gamut);
        using var bitmap = new SKBitmap(new SKImageInfo(1, 1, SKColorType.Rgba8888, SKAlphaType.Premul, colorSpace));
        bitmap.Erase(SKColors.White);
        using var png = bitmap.Encode(SKEncodedImageFormat.Png, 100) ?? throw new InvalidOperationException("PNG 인코딩 실패");
        return ExtractPngIcc(png.ToArray()) ?? throw new InvalidOperationException("ICC 프로필을 만들지 못했습니다.");
    }

    /// <summary>PNG 의 iCCP 청크(이름 \0 압축방식 zlib 데이터)에서 ICC 프로필을 꺼낸다.</summary>
    internal static byte[]? ExtractPngIcc(byte[] png)
    {
        var pos = 8; // PNG 서명
        while (pos + 12 <= png.Length)
        {
            var length = (int)BinaryPrimitives.ReadUInt32BigEndian(png.AsSpan(pos));
            var type = Encoding.ASCII.GetString(png, pos + 4, 4);
            if (type == "iCCP")
            {
                var data = png.AsSpan(pos + 8, length);
                var nameEnd = data.IndexOf((byte)0);
                if (nameEnd < 0 || nameEnd + 2 > data.Length)
                {
                    return null;
                }

                using var input = new MemoryStream(data[(nameEnd + 2)..].ToArray());
                using var zlib = new ZLibStream(input, CompressionMode.Decompress);
                using var output = new MemoryStream();
                zlib.CopyTo(output);
                return output.ToArray();
            }

            if (type == "IDAT")
            {
                return null; // iCCP 는 IDAT 앞에 온다
            }

            pos += 12 + length;
        }

        return null;
    }
}
