using System.Collections.Concurrent;

internal static class InstallPaths
{
    private static readonly ConcurrentDictionary<string, byte> Chunks = new(StringComparer.OrdinalIgnoreCase);

    public static void Validate(string part)
    {
        if (string.IsNullOrWhiteSpace(part) || Path.IsPathRooted(part) || part.Contains(':') ||
            part.Split('/', '\\').Any(p => p.EndsWith('.') || p.EndsWith(' ')))
            throw new InvalidDataException("资源路径无效");
    }

    public static string Child(string root, params string[] parts)
    {
        foreach (string part in parts) Validate(part);
        string full = Path.GetFullPath(Path.Combine(parts), root);
        if (parts.Length == 2 && parts[0] is "chunk" or "ldiff") Chunks.TryAdd(full, 0);
        return full;
    }

    public static void ClearChunks(string folder)
    {
        foreach (string file in Chunks.Keys)
            if (Path.GetDirectoryName(file) == folder) File.Delete(file);
    }

    public static async Task CommitConfig(string path, string text, CancellationToken token)
    {
        string temp = path + "." + Guid.NewGuid().ToString("N") + ".tmp";
        try
        {
            await File.WriteAllTextAsync(temp, text, token);
            token.ThrowIfCancellationRequested();
            File.Move(temp, path, true);
        }
        finally { File.Delete(temp); }
    }

    public static string CheckRoot(string root)
    {
        if (!Path.IsPathFullyQualified(root) || root.StartsWith(@"\\"))
            throw new InvalidDataException("请选择本机磁盘上的专用游戏目录");
        var dir = new DirectoryInfo(root);
        if (dir.Parent == null || File.Exists(dir.FullName) || File.Exists(dir.Parent.FullName))
            throw new InvalidDataException("游戏目录无效，请重新选择");
        for (DirectoryInfo? p = dir; p != null; p = p.Parent)
            if (p.LinkTarget != null || p.Exists && p.Attributes.HasFlag(FileAttributes.ReparsePoint))
                throw new InvalidDataException("游戏目录中包含链接，请使用实际路径");
        return Path.TrimEndingDirectorySeparator(dir.FullName);
    }

    public static void CheckTree(string path, CancellationToken token)
    {
        var options = new EnumerationOptions { AttributesToSkip = 0, RecurseSubdirectories = true, IgnoreInaccessible = false };
        foreach (var entry in new DirectoryInfo(path).EnumerateFileSystemInfos("*", options))
        {
            token.ThrowIfCancellationRequested();
            if (entry.Attributes.HasFlag(FileAttributes.ReparsePoint))
                throw new InvalidDataException("游戏目录包含链接，已停止写入");
        }
    }
}
