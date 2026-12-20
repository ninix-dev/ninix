// Starward.Core 0.19.6 (7970990), Copyright (c) 2023 Scighost, MIT (../LICENSE-Starward).
#nullable disable warnings
using System.Text.Json.Serialization;

namespace Starward.Core.DeviceFp;

public sealed class DeviceFpRequest
{
    [JsonPropertyName("device_id")]
    public string DeviceId { get; set; }

    [JsonPropertyName("seed_id")]
    public string SeedId { get; set; }

    [JsonPropertyName("seed_time")]
    public string SeedTime { get; set; }

    [JsonPropertyName("platform")]
    public string Platform { get; set; }

    [JsonPropertyName("device_fp")]
    public string DeviceFp { get; set; }

    [JsonPropertyName("app_name")]
    public string AppName { get; set; }

    [JsonPropertyName("bbs_device_id")]
    public string? BbsDeviceId { get; set; }

    [JsonPropertyName("hoyolab_device_id")]
    public string? HoyolabDeviceId { get; set; }

    [JsonPropertyName("ext_fields")]
    public string ExtFields { get; set; } = "{}";
}
