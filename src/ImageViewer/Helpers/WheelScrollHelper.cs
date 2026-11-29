using Avalonia;

namespace ImageViewer.Helpers;

/// <summary>
/// 마우스 휠 / 트랙패드 / macOS 부드러운 스크롤 유틸리티(Mos 등)의 연속 스크롤 이벤트를
/// 이산 단계(이전/다음 이미지, 확대/축소)로 자동 정규화한다.
///
/// - 일반 휠(Windows/Linux 및 macOS 일반 마우스): 정수 델타(±1 등)는 지연 없이 즉시 1단계 반응한다.
/// - 부드러운 스크롤(Mos, 트랙패드, Magic Mouse):
///   1) 제스처 시작 시 즉시 1단계 반응한다(선행 에지).
///   2) Mos 의 감속(ease-out) 꼬리나 트랙패드 관성 구간에서는 추가 단계를 억제해
///      1칸 굴림에 이미지가 여러 장 건너뛰거나 배율이 급변하지 않게 한다.
///   3) 감속 중 새 휠 클릭으로 속도가 다시 올라가거나(재가속), 손가락/휠을 계속 굴리는
///      연속 스크롤이 유지되면 일정 간격으로 자연스럽게 다음 단계를 실행한다.
/// </summary>
public sealed class WheelStepFilter
{
    private readonly double _startThreshold;
    private readonly long _idleResetMs;
    private readonly long _minReaccelIntervalMs;
    private readonly long _minSustainedIntervalMs;
    private readonly double _sustainedMinAccumulated;
    private readonly double _sustainedPeakMultiplier;
    private readonly double _sustainedMinSpeedRatio;
    private readonly bool _isMacOs;

    private long _lastEventMs = long.MinValue;
    private long _lastStepMs = long.MinValue;
    private int _direction;
    private double _accumulated;
    private double _peakDelta;
    private double _troughDelta = double.MaxValue;
    private bool _hasDecelerated;
    private bool _inSmoothStream;
    private int _gestureSteps;

    /// <summary>이미지 이동(이전/다음)용 필터를 만든다.</summary>
    public static WheelStepFilter CreateForNavigation(bool? isMacOs = null) => new(
        startThreshold: 0.05,
        idleResetMs: 220,
        minReaccelIntervalMs: 80,
        minSustainedIntervalMs: 140,
        sustainedMinAccumulated: 1.6,
        sustainedPeakMultiplier: 4.5,
        sustainedMinSpeedRatio: 0.65,
        isMacOs: isMacOs ?? OperatingSystem.IsMacOS());

    /// <summary>확대/축소용 필터를 만든다.</summary>
    public static WheelStepFilter CreateForZoom(bool? isMacOs = null) => new(
        startThreshold: 0.05,
        idleResetMs: 200,
        minReaccelIntervalMs: 55,
        minSustainedIntervalMs: 85,
        sustainedMinAccumulated: 1.0,
        sustainedPeakMultiplier: 3.5,
        sustainedMinSpeedRatio: 0.60,
        isMacOs: isMacOs ?? OperatingSystem.IsMacOS());

    internal WheelStepFilter(
        double startThreshold,
        long idleResetMs,
        long minReaccelIntervalMs,
        long minSustainedIntervalMs,
        double sustainedMinAccumulated,
        double sustainedPeakMultiplier,
        double sustainedMinSpeedRatio,
        bool isMacOs)
    {
        _startThreshold = startThreshold;
        _idleResetMs = idleResetMs;
        _minReaccelIntervalMs = minReaccelIntervalMs;
        _minSustainedIntervalMs = minSustainedIntervalMs;
        _sustainedMinAccumulated = sustainedMinAccumulated;
        _sustainedPeakMultiplier = sustainedPeakMultiplier;
        _sustainedMinSpeedRatio = sustainedMinSpeedRatio;
        _isMacOs = isMacOs;
    }

    public void Reset()
    {
        _lastEventMs = long.MinValue;
        _lastStepMs = long.MinValue;
        _direction = 0;
        _accumulated = 0;
        _peakDelta = 0;
        _troughDelta = double.MaxValue;
        _hasDecelerated = false;
        _inSmoothStream = false;
        _gestureSteps = 0;
    }

    /// <summary>
    /// 현재 휠 이벤트의 수직 델타를 받아 이번에 실행할 단계 방향(-1, 0, +1)을 반환한다.
    /// </summary>
    public int Process(double deltaY) => Process(deltaY, Environment.TickCount64);

    internal int Process(double deltaY, long nowMs)
    {
        var mag = Math.Abs(deltaY);
        if (mag < 1e-6)
        {
            return 0;
        }

        var dir = Math.Sign(deltaY);
        var dt = _lastEventMs == long.MinValue ? long.MaxValue : nowMs - _lastEventMs;
        _lastEventMs = nowMs;

        // 일정 시간 멈췄거나 방향이 바뀌면 새 제스처로 시작한다.
        if (dt > _idleResetMs || dir != _direction)
        {
            _direction = dir;
            _accumulated = 0;
            _peakDelta = 0;
            _troughDelta = double.MaxValue;
            _hasDecelerated = false;
            _inSmoothStream = false;
            _gestureSteps = 0;
        }

        var isIntegerStep = IsIntegerStep(mag);
        if (!isIntegerStep || (_isMacOs && dt < 45))
        {
            _inSmoothStream = true;
        }

        // 일반 이산 마우스 휠(정수 델타, 부드러운 스크롤 스트림이 아님)은 지연 없이 즉시 1단계 반응한다.
        if (!_inSmoothStream && isIntegerStep)
        {
            EmitStep(nowMs, mag);
            return dir;
        }

        _accumulated += mag;

        // 새 제스처의 첫 단계(선행 에지): 미세한 트랙패드 스침만 거르고 즉시 반응한다.
        if (_gestureSteps == 0)
        {
            if (_accumulated >= _startThreshold)
            {
                EmitStep(nowMs, mag);
                return dir;
            }

            return 0;
        }

        var dtSinceStep = nowMs - _lastStepMs;

        // 현재 임펄스의 상승(램프업) 구간인지, 정점을 지나 감속(꼬리)에 진입했는지 추적한다.
        if (!_hasDecelerated)
        {
            if (mag >= _peakDelta)
            {
                _peakDelta = mag;
                _troughDelta = mag;
            }
            else if (mag < _peakDelta * 0.80)
            {
                _hasDecelerated = true;
                _troughDelta = mag;
            }
        }
        else if (mag < _troughDelta)
        {
            _troughDelta = mag;
        }

        // 1) 재가속 감지: 감속 꼬리 도중 새 휠 클릭(Mos 다음 칸)이 들어와 속도가 뚜렷이 튀어 오름.
        if (_hasDecelerated &&
            dtSinceStep >= _minReaccelIntervalMs &&
            mag >= 0.12 &&
            mag > _troughDelta * 1.40)
        {
            EmitStep(nowMs, mag);
            return dir;
        }

        // 2) 연속 스크롤 유지: 감속 꼬리가 아닌 일정 속도 이상의 연속 스크롤이 지속될 때
        //    현재 스트림의 최대 속도(_peakDelta)에 비례한 임계치로 자동 조절해 한 단계씩 진행한다.
        var adaptiveThreshold = Math.Max(_sustainedMinAccumulated, _peakDelta * _sustainedPeakMultiplier);
        if (dtSinceStep >= _minSustainedIntervalMs &&
            mag >= Math.Max(0.15, _peakDelta * _sustainedMinSpeedRatio) &&
            _accumulated >= adaptiveThreshold)
        {
            EmitStep(nowMs, mag);
            return dir;
        }

        return 0;
    }

    private void EmitStep(long nowMs, double mag)
    {
        _lastStepMs = nowMs;
        _accumulated = 0;
        _peakDelta = mag;
        _troughDelta = mag;
        _hasDecelerated = false;
        _gestureSteps++;
    }

    private static bool IsIntegerStep(double mag) =>
        mag >= 0.99 && Math.Abs(mag - Math.Round(mag)) < 0.01;
}

/// <summary>연속 픽셀 스크롤(Shift+휠 상하 이동, 썸네일 줄 가로 스크롤)의 OS별 델타 보정.</summary>
public static class WheelScrollHelper
{
    /// <summary>
    /// 가로 썸네일 줄에서 사용할 주 스크롤 델타를 고르고, macOS 부드러운 스크롤(Mos/트랙패드)의 과민한
    /// 누적 이동량을 적절히 완화한다.
    /// </summary>
    public static double GetHorizontalStripDelta(Vector delta, bool? isMacOs = null)
    {
        var primary = Math.Abs(delta.X) > Math.Abs(delta.Y) ? delta.X : delta.Y;
        return ScaleContinuousDelta(primary, isMacOs);
    }

    /// <summary>
    /// 연속 이동(Shift+휠, 썸네일 스크롤) 델타를 OS에 맞게 보정한다.
    /// macOS Mos/트랙패드는 1칸당 다수의 소수점 픽셀 이벤트를 보내 총합이 크게 나오므로 절반 수준으로 완화한다.
    /// </summary>
    public static double ScaleContinuousDelta(double delta, bool? isMacOs = null)
    {
        if (Math.Abs(delta) < 1e-6)
        {
            return 0;
        }

        var mac = isMacOs ?? OperatingSystem.IsMacOS();
        if (!mac)
        {
            return delta;
        }

        // macOS 의 정밀/부드러운 스크롤(Mos 포함)은 델타 총합이 일반 휠 대비 2~4배 크므로 감도를 낮춘다.
        return delta * 0.45;
    }
}
