using Avalonia.Input;
using ImageViewer.Helpers;
using ImageViewer.Views;

namespace ImageViewer.Tests;

public class ArchiveExtensionTests
{
    [Theory]
    [InlineData(@"D:\Archives\images.ZIP", true)]
    [InlineData("comic.cbz", true)]
    [InlineData("photos.7z", true)]
    [InlineData("comic.CB7", true)]
    [InlineData("scan.rar", true)]
    [InlineData("comic.cbr", true)]
    [InlineData("backup.tar", true)]
    [InlineData("comic.cbt", true)]
    [InlineData("photo.jpg", false)]
    [InlineData("archive.tar.gz", false)] // 압축된 TAR 은 지원하지 않는다
    [InlineData("noext", false)]
    [InlineData(null, false)]
    public void Archive_files_are_recognized_by_extension(string? path, bool expected) =>
        Assert.Equal(expected, ImageFormatHelper.IsArchiveFile(path));
}

/// <summary>Del 삭제 확인 등 예 / 아니오 대화 상자의 키보드 조작.</summary>
public class MessageBoxKeyTests
{
    [Theory]
    [InlineData(Key.Left, DialogKeyAction.FocusPrimary)]
    [InlineData(Key.Right, DialogKeyAction.FocusSecondary)]
    [InlineData(Key.Up, DialogKeyAction.Toggle)]
    [InlineData(Key.Down, DialogKeyAction.Toggle)]
    [InlineData(Key.Enter, DialogKeyAction.Activate)]
    [InlineData(Key.Space, DialogKeyAction.Activate)]
    [InlineData(Key.A, DialogKeyAction.None)]
    internal void Arrow_keys_choose_and_enter_activates(Key key, DialogKeyAction expected) =>
        Assert.Equal(expected, MessageBoxWindow.GetKeyAction(key));
}
