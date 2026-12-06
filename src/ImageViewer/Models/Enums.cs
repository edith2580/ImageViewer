namespace ImageViewer.Models;

/// <summary>이미지 크기 조절 모드 (단축키 0 / 7 / 8 / 9).</summary>
public enum DisplayMode
{
    Original,
    FitWidth,
    FitHeight,
    /// <summary>비율을 유지한 채 이미지 전체를 창에 맞춰 최대한 크게 표시 (잘리지 않음).</summary>
    Fill,
}

/// <summary>
/// 화면 색 관리. 이미지를 어떤 색 공간으로 변환해 모니터에 보낼지.
/// </summary>
public enum ColorManagementMode
{
    /// <summary>모니터 색 프로필을 따른다 (광색역 모니터면 광색역, 운영체제가 색을 맞추는 중이면 sRGB).</summary>
    Auto,

    /// <summary>항상 sRGB (광색역 색은 sRGB 범위로 줄인다).</summary>
    Srgb,

    /// <summary>모니터를 Display P3 로 보고 변환 (프로필이 없는 P3 모니터용).</summary>
    DisplayP3,

    /// <summary>모니터를 Adobe RGB 로 보고 변환.</summary>
    AdobeRgb,
}

/// <summary>화면 표시용 이미지 필터 (단축키 U / I / S).</summary>
public enum ImageFilter
{
    None,
    Smooth,
    SmoothSharpen,
}

public enum SlideShowMode
{
    Sequential,
    Random,
}

public enum MouseWheelAction
{
    Zoom,
    Navigate,
}

public enum ImageSourceType
{
    File,

    /// <summary>압축 파일 안의 항목 (ZIP · CBZ · 7z · CB7 · RAR · CBR · TAR · CBT). 이름은 예전 호환을 위해 유지한다.</summary>
    Zip,
}

public enum ViewerBackground
{
    Black,
    DarkGray,
    Gray,
    White,
    Checkerboard,
}

/// <summary>코믹 뷰어(2페이지 보기) 페이지 방향.</summary>
public enum ComicReadingDirection
{
    /// <summary>좌 → 우 ([1p, 2p]).</summary>
    LeftToRight,

    /// <summary>우 → 좌 ([2p, 1p]).</summary>
    RightToLeft,
}
