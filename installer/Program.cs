using System.Diagnostics;
using System.Globalization;
using System.Net;
using System.Text;
using System.Text.Json;
using Microsoft.Extensions.DependencyInjection;
using Starward.Core;
using Starward.Core.HoYoPlay;
using Starward.GameInstall;
using Starward.GameInstall.HotUpdate;
using Starward.GameInstall.Model;
using Starward.GameInstall.Service;
using Starward.GameInstall.Step;

internal record Request(string op, string biz, string path, string cache, int audio, bool fresh, string target);

internal static class Program
{
    private static void Send(object message) => Console.WriteLine(JsonSerializer.Serialize(message));

    static async Task<int> Main()
    {
        Console.InputEncoding = Console.OutputEncoding = new UTF8Encoding(false);
        CultureInfo.CurrentUICulture = CultureInfo.GetCultureInfo("zh-CN");
        using var stop = new CancellationTokenSource();
        try
        {
            var request = JsonSerializer.Deserialize<Request>(Console.ReadLine() ?? "") ?? throw new InvalidDataException();
            _ = Task.Run(() =>
            {
                // Rust owns the pipe. An unexpected launcher exit also stops writes.
                if (Console.ReadLine() == "pause" || request.op != "info") stop.Cancel();
            });
            await Execute(request, stop.Token);
            return 0;
        }
        catch (OperationCanceledException) when (stop.IsCancellationRequested)
        {
            Send(new { kind = "paused" });
            return 0;
        }
        catch (Exception e)
        {
            string message = e switch
            {
                OperationCanceledException => "连接超时，请重试",
                UnauthorizedAccessException => "目录没有写入权限，请选择其他位置",
                HttpRequestException http => $"连接游戏服务器失败 {http.StatusCode}",
                _ => e.GetBaseException().Message
            };
            Send(new { kind = "error", message });
            Console.Error.WriteLine(e);
            return 1;
        }
    }

    static ServiceProvider Services()
    {
        var services = new ServiceCollection();
        services.AddLogging();
        services.AddHttpClient("", c => c.Timeout = TimeSpan.FromSeconds(45))
            .ConfigurePrimaryHttpMessageHandler(() => new SocketsHttpHandler
            {
                AutomaticDecompression = DecompressionMethods.All, UseCookies = false,
                ConnectTimeout = TimeSpan.FromSeconds(12)
            });
        services.AddFusionCache();
        services.AddScoped<HoYoPlayService>().AddScoped<GameConfigService>().AddScoped<GameResourceService>()
            .AddScoped<GenshinDispatchClient>().AddScoped<GenshinHotUpdateService>()
            .AddSingleton<HttpService>().AddSingleton<DownloadService>();
        return services.BuildServiceProvider();
    }

    static async Task Execute(Request r, CancellationToken token)
    {
        string exe = r.biz switch
        {
            "hk4e_cn" => "YuanShen.exe",
            "hk4e_global" => "GenshinImpact.exe",
            "hkrpg_cn" or "hkrpg_global" => "StarRail.exe",
            "nap_cn" or "nap_global" => "ZenlessZoneZero.exe",
            "bh3_cn" or "bh3_global" => "BH3.exe",
            "hyg_cn" or "hyg_global" => "PetitPlanet.exe",
            "abc_cn" or "abc_global" => "NexusAnima.exe",
            _ => throw new InvalidDataException("不支持此游戏或渠道")
        };
        var operation = r.op switch
        {
            "info" => GameInstallOperation.None,
            "install" when r.fresh => GameInstallOperation.Install,
            "update" when !r.fresh => GameInstallOperation.Update,
            "pre" when !r.fresh => GameInstallOperation.Predownload,
            "hot" when !r.fresh && r.biz.StartsWith("hk4e_") => GameInstallOperation.HotUpdate,
            _ => throw new InvalidDataException("此游戏不支持该任务")
        };
        string root = InstallPaths.CheckRoot(r.path);
        string marker = Path.Combine(root, ".ninix-install");
        bool bundledAudio = r.biz is "bh3_cn" or "bh3_global";
        string signature = $"{r.biz}/{r.audio}";
        string executable = Path.Combine(root, exe);
        var ini = await GameConfigService.GetGameConfigIniAsync(root, token) ?? new GameConfigIni();
        bool resume = File.Exists(marker) && await File.ReadAllTextAsync(marker, token) == signature;
        if (r.fresh)
        {
            if (bundledAudio ? r.audio != 0 : r.audio is < 1 or > 15)
                throw new InvalidDataException(bundledAudio ? "崩坏3 使用游戏内置语音" : "请至少选择一种语音");
            if (Directory.Exists(root) && Directory.EnumerateFileSystemEntries(root).Any() && (!resume || ini.GameVersion != null))
                throw new InvalidDataException("目标目录非空，请换个位置或添加已安装游戏");
            ini.Channel = ini.SubChannel = 1;
            ini.GameBiz = r.biz;
        }
        else if (!File.Exists(executable) || ini.GameVersion == null || ini.GameBiz != r.biz || ini.Channel != 1 || ini.SubChannel != 1)
            throw new InvalidDataException("请检查游戏目录、官服渠道和 config.ini 中的版本与区服");

        GameInstallEnv.CacheFolder = Path.GetFullPath(r.cache);
        Directory.CreateDirectory(GameInstallEnv.CacheFolder);
        using var provider = Services();
        using var scope = provider.CreateScope();
        var sp = scope.ServiceProvider;
        var api = sp.GetRequiredService<HoYoPlayService>();
        var settings = sp.GetRequiredService<GameConfigService>();
        bool global = r.biz.EndsWith("_global");
        var launcher = new LauncherConfig(global ? LauncherId.GlobalOfficial : LauncherId.ChinaOfficial,
            1, 1, global ? ServerRegion.HoYoverse : ServerRegion.miHoYo);
        // 由当前官方目录解析产品 ID，避免旧版引擎的静态映射缺少新游戏。
        var games = await api.GetGameInfosAsync(launcher, token);
        var product = games.SingleOrDefault(g => g.GameBiz.Value == r.biz)
            ?? throw new InvalidDataException("官方目录中没有该游戏");
        if (product.DisplayStatus != GameInfoDisplayStatus.LAUNCHER_GAME_DISPLAY_STATUS_AVAILABLE)
            throw new InvalidDataException("此游戏暂未开放客户端下载");
        var game = new GameId(product.Id, product.GameBiz);
        if (r.biz == "bh3_global")
        {
            // 崩坏3 的海外版本共用 biz，更新时不能用欧美服覆盖其他服务器。
            string id = ini.Settings.GetValueOrDefault("game_id") ?? (r.fresh ? GameId.bh3_glb : "");
            if (!product.GameServerConfigs.Any(s => s.GameId == id))
                throw new InvalidDataException("无法确认崩坏3的海外服务器，请使用官方启动器更新");
            game = new GameId(id, product.GameBiz);
            ini.Settings["game_id"] = id;
        }
        var config = await api.GetGameConfigAsync(game, token) ?? throw new InvalidDataException("未获取到游戏配置");
        if (!string.Equals(config.ExeFileName, exe, StringComparison.OrdinalIgnoreCase) ||
            config.DefaultDownloadMode != DownloadMode.DOWNLOAD_MODE_CHUNK)
            throw new InvalidDataException($"暂不支持该安装包 {config.ExeFileName} {config.DefaultDownloadMode}");
        var branch = await api.GetGameBranchAsync(game, token) ?? throw new InvalidDataException("未获取到版本信息");
        string latest = branch.Main.Tag;
        var version = Version.Parse(latest);
        var local = ini.GameVersion;
        if (local > version) throw new InvalidDataException("本地版本高于正式服，已禁止降级");
        var audio = r.fresh ? (AudioLanguage)r.audio : await settings.GetAudioLanguageAsync(game, root, token);
        var scenario = r.fresh ? CategoryScenario.CATEGORY_SCENARIO_FULL : await settings.GetCategoryScenarioAsync(game, root, token);
        var pre = local == version && Version.TryParse(branch.PreDownload?.Tag, out var next) && next > version
            ? branch.PreDownload.Tag : "";
        bool cached = pre != "" && ini.Settings.GetValueOrDefault("predownload") == $"{local},{pre},{audio}";
        var drive = new DriveInfo(Path.GetPathRoot(root)!);
        long bytes = 0, disk = 0;
        if (r.fresh)
        {
            var build = await api.GetGameSophonChunkBuildAsync(game, branch.Main, null, token)
                ?? throw new InvalidDataException("未获取到分块信息");
            var size = GameResourceService.GetChunkDownloadPackageSize(branch.Main, build, scenario, audio);
            bytes = size.CompressedGameBytes + size.CompressedAudioBytes;
            disk = size.UncompressedGameBytes + size.UncompressedAudioBytes;
            if (disk <= 0 || bytes <= 0) throw new InvalidDataException("游戏清单为空");
        }
        if (r.op == "info")
        {
            Send(new { kind = "info", latest, local = local?.ToString() ?? "", pre, cached, resume, bytes, disk,
                free = drive.AvailableFreeSpace, audio = (int)audio });
            return;
        }
        if (r.target != (r.op == "pre" ? pre : latest) || string.IsNullOrEmpty(r.target) ||
            (r.op is "pre" or "hot" && local != version) || (r.op == "update" && local == version))
            throw new InvalidDataException("可用版本已变化，请重新检查");
        if (drive.AvailableFreeSpace < (resume ? 0 : disk) + (256L << 20))
            throw new IOException("可用磁盘空间不足");
        token.ThrowIfCancellationRequested();
        Directory.CreateDirectory(root);
        using var lease = new FileStream(Path.Combine(root, ".ninix-lock"), FileMode.CreateNew, FileAccess.Write,
            FileShare.None, 1, FileOptions.DeleteOnClose);
        InstallPaths.CheckTree(root, token);
        CheckRunning(exe);
        if (r.fresh && !resume)
        {
            if (Directory.EnumerateFileSystemEntries(root).Any(p => p != lease.Name))
                throw new InvalidDataException("游戏目录不再为空");
            await InstallPaths.CommitConfig(marker, signature, token);
        }
        var context = new GameInstallContext
        {
            LauncherConfig = launcher, GameId = game, InstallPath = root, Operation = operation,
            AudioLanguage = audio, CategoryScenario = scenario, ServiceScope = scope, GameConfig = config,
            ConfigIni = ini, DownloadParallelism = 3, PatchParallelism = 1, State = RunnerState.Running,
            CutsceneBlockList = []
        };
        await RunSteps(context, sp, token);
        token.ThrowIfCancellationRequested();
        if (r.op != "hot")
        {
            if (!File.Exists(executable) || ini.GameVersion != version) throw new InvalidDataException("游戏文件不完整，请重试");
            await GameConfigService.SetGameConfigIniAsync(root, ini, token);
        }
        if (r.fresh) File.Delete(marker);
        Send(new { kind = "done", executable });
    }

    static void CheckRunning(string exe)
    {
        var processes = Process.GetProcessesByName(Path.GetFileNameWithoutExtension(exe));
        foreach (var process in processes) process.Dispose();
        if (processes.Length > 0) throw new IOException("请先退出游戏再继续");
    }

    static async Task RunSteps(GameInstallContext ctx, IServiceProvider sp, CancellationToken token)
    {
        List<StepBase> steps = ctx.Operation switch
        {
            GameInstallOperation.Install => [new PrepareStep(ctx, sp), new ChunkInstallStep(ctx, sp)],
            GameInstallOperation.Update => [new ChunkUpdateStep(ctx, sp), new ChunkRepairStep(ctx, sp)],
            GameInstallOperation.HotUpdate => [new GenshinHotUpdateStep(ctx, sp)],
            GameInstallOperation.Predownload => [new ChunkPredownloadStep(ctx, sp)],
            _ => throw new InvalidDataException()
        };
        if (ctx.Operation is GameInstallOperation.Install or GameInstallOperation.Update)
            steps.AddRange([new WpfPackageStep(ctx, sp), new GameChannelSdkStep(ctx, sp),
                new PluginStep(ctx, sp), new DeprecatedFileStep(ctx, sp)]);
        ctx.StepList = steps;
        foreach (var step in steps)
        {
            token.ThrowIfCancellationRequested();
            ctx.Step = RunnerStep.Pending;
            ctx.ClearProgress();
            await step.PrepareAsync(token);
            if (step.SkipStep) continue;
            var task = step.ExecuteAsync(token);
            while (!task.IsCompleted)
            {
                ctx.RefreshSpeed();
                Send(new { kind = "progress", step = ctx.Step.ToString(), percent = ctx.PercentProgress,
                    speed = ctx.NetworkSpeed, finished = ctx.NetworkFinishedBytes, total = ctx.NetworkTotalBytes });
                await Task.WhenAny(task, Task.Delay(350));
            }
            await task;
        }
    }
}
