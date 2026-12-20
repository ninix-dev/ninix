// Adapted from Starward 0.19.6, Copyright (c) 2023 Scighost, MIT (../LICENSE-Starward).
namespace Starward.Core.DeviceFp;

// Only used on the first registration. The launcher owns persistence and HTTP.
internal static class DeviceService
{
    internal const long AppReleaseTimestamp = 1795579200;

    internal static DeviceFpRequest CreateProfile()
    {
        var device = AndroidDeviceInfo.CreateRandom();
        device.AppName = "bbs_cn";
        device.ExtFields.PackageName = "com.mihoyo.hyperion";
        device.ExtFields.PackageVersion = "2.44.0";
        return device.ToRequest();
    }
}
