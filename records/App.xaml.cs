using Microsoft.UI.Xaml;
using Starward.Features.GameRecord;
using System;

namespace Starward.Language
{
    public static class Lang
    {
        public static string HoyolabToolboxPage_BattleChronicle => "战绩";
        public static string Common_Save => "保存";
        public static string Common_Copy => "复制";
    }
}

namespace Starward
{
    internal static class Program
    {
        [STAThread]
        private static void Main(string[] args)
        {
            if (args is ["--device-profile"])
            {
                using var output = Console.OpenStandardOutput();
                System.Text.Json.JsonSerializer.Serialize(output, Core.DeviceFp.DeviceService.CreateProfile());
                return;
            }
            WinRT.ComWrappersSupport.InitializeComWrappers();
            Application.Start(_ =>
            {
                var queue = Microsoft.UI.Dispatching.DispatcherQueue.GetForCurrentThread();
                System.Threading.SynchronizationContext.SetSynchronizationContext(
                    new Microsoft.UI.Dispatching.DispatcherQueueSynchronizationContext(queue));
                new App();
            });
        }
    }

    public partial class App : Application
    {
        private BBSWebBridgeWindow? window;

        public App() => InitializeComponent();

        protected override void OnLaunched(LaunchActivatedEventArgs args)
        {
            try
            {
                var link = new RecordLink();
                window = new BBSWebBridgeWindow(link);
                link.Listen(window);
            }
            catch
            {
                Environment.ExitCode = 2;
                Exit();
            }
        }
    }
}
