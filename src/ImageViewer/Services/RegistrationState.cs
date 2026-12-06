namespace ImageViewer.Services;

/// <summary>탐색기 메뉴 · 기본 앱 · Linux 데스크톱 엔트리 등록 상태.</summary>
public enum RegistrationState
{
    /// <summary>등록되어 있지 않다 (또는 다른 실행 파일로 등록되어 있다).</summary>
    None,

    /// <summary>
    /// 이 실행 파일로 등록되어 있지만, 등록한 뒤 새로 지원하게 된 형식(예: 7z · RAR)이 빠져 있거나 메뉴 이름 등이 예전 것이다.
    /// 사용자가 이미 등록에 동의했으므로 시작할 때 조용히 다시 등록한다.
    /// </summary>
    Outdated,

    /// <summary>이 실행 파일로 빠짐없이 등록되어 있다.</summary>
    Current,
}
