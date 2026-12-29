// The signed outer EXE contains only the normal eight-file Glass Setup kit.
using Microsoft.Win32.SafeHandles;
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Security.Cryptography.X509Certificates;
using System.Security.Principal;
using System.Windows.Forms;
using FileTime = System.Runtime.InteropServices.ComTypes.FILETIME;

[assembly: AssemblyTitle("Glass Setup")]
[assembly: AssemblyProduct("Glass")]
[assembly: AssemblyFileVersion("@VERSION@")]
[assembly: AssemblyDescription("Glass.Desktop Standalone SHA256 @Release.json@")]
[assembly: DefaultDllImportSearchPaths(DllImportSearchPath.System32)]

internal static class GlassStandalone
{
    // Never use a name supplied by a manifest, command line or archive as a path.
    static readonly Dictionary<string, string> Kit = new Dictionary<string, string> {
        { "GlassSetup.exe", "@GlassSetup.exe@" },
        { "Release.json", "@Release.json@" },
        { "Setup-Glass.ps1", "@Setup-Glass.ps1@" },
        { "Manage-Glass.ps1", "@Manage-Glass.ps1@" },
        { "New-GlassRestorePoint.ps1", "@New-GlassRestorePoint.ps1@" },
        { "Test-GlassDeployment.ps1", "@Test-GlassDeployment.ps1@" },
        { "Glass.msix", "@Glass.msix@" },
        { "accounts.html", "@accounts.html@" }
    };

    [STAThread]
    static int Main(string[] args)
    {
        if (args.Length != 0 || !Environment.UserInteractive) return 1;
        try
        {
            using (var identity = WindowsIdentity.GetCurrent())
                if (new WindowsPrincipal(identity).IsInRole(WindowsBuiltInRole.Administrator))
                    throw new InvalidOperationException("Open Glass Setup normally from your Windows account without administrator privileges.");

            Environment.CurrentDirectory = Environment.SystemDirectory;
            var assembly = Assembly.GetExecutingAssembly();
            string self = assembly.Location;
            CheckFolder(Path.GetDirectoryName(self));
            if (!String.Equals(self, Application.ExecutablePath, StringComparison.OrdinalIgnoreCase) ||
                assembly.GetManifestResourceNames().Length != Kit.Count)
                throw new InvalidDataException("Open the original Glass installer directly.");

            // Never unpack beside the download or use a caller-provided working directory.
            string root = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Temp");
            CheckFolder(root);
            if (new DriveInfo(Path.GetPathRoot(root)).AvailableFreeSpace < 72L * 1024 * 1024)
                throw new IOException("Allow 72 MiB of free space for temporary setup files.");
            FileIdentity tempId;
            using (var installer = OpenRegular(self))
            using (var temp = OpenDirectory(root, out tempId))
            {
                VerifySignature(installer, self);
                return StartSetup(assembly, root);
            }
        }
        catch (Exception error)
        {
            MessageBox.Show(error.Message, "Glass Setup", MessageBoxButtons.OK, MessageBoxIcon.Warning);
            return 1;
        }
    }

    static int StartSetup(Assembly assembly, string root)
    {
        string folder = Path.Combine(root, "Glass-Setup-" + Guid.NewGuid().ToString("N"));
        var held = new Dictionary<string, FileStream>();
        var created = new Dictionary<string, FileIdentity>();
        // CreateDirectoryW fails on collisions, including existing directories.
        if (!CreateDirectoryW(folder, IntPtr.Zero))
            throw new IOException("Windows could not create a private temporary folder for Glass Setup.");
        FileIdentity folderId;
        var directory = OpenDirectory(folder, out folderId);
        try
        {
            foreach (var entry in Kit)
            {
                string path = Path.Combine(folder, entry.Key);
                var resource = assembly.GetManifestResourceInfo(entry.Key);
                if (resource == null || resource.ResourceLocation !=
                    (ResourceLocation.Embedded | ResourceLocation.ContainedInManifestFile))
                    throw new InvalidDataException("The installer is missing " + entry.Key + ".");

                FileIdentity original;
                using (var input = assembly.GetManifestResourceStream(entry.Key))
                using (var output = File.Open(path, FileMode.CreateNew, FileAccess.ReadWrite, FileShare.None))
                {
                    original = Inspect(output.SafeFileHandle, false);
                    created.Add(path, original);
                    input.CopyTo(output);
                }
                var file = OpenRegular(path);
                held.Add(entry.Key, file);
                using (var sha = SHA256.Create())
                    if (!original.SameFile(Inspect(file.SafeFileHandle, false)) ||
                        BitConverter.ToString(sha.ComputeHash(file)).Replace("-", "") != entry.Value)
                        throw new InvalidDataException("Glass Setup could not verify " + entry.Key + ".");
            }
            string launcher = Path.Combine(folder, "GlassSetup.exe");
            VerifySignature(held["GlassSetup.exe"], launcher);
            var info = FileVersionInfo.GetVersionInfo(launcher);
            if (info.FileVersion != "@VERSION@" || info.Comments != "Glass.Desktop SHA256 " + Kit["Release.json"] ||
                Directory.GetFileSystemEntries(folder).Length != Kit.Count)
                throw new InvalidDataException("The setup files do not belong to this release.");

            using (var setup = Process.Start(new ProcessStartInfo {
                FileName = launcher, UseShellExecute = false, WorkingDirectory = Environment.SystemDirectory
            }))
            {
                setup.WaitForExit();
                return setup.ExitCode;
            }
        }
        finally
        {
            foreach (var file in held.Values) file.Dispose();
            // Keep the directory pinned until the last owned file is gone.
            foreach (var file in created) RemoveOwned(file.Key, file.Value);
            directory.Dispose();
            RemoveOwned(folder, folderId);
        }
    }

    static void CheckFolder(string path)
    {
        if (String.IsNullOrEmpty(path) || path.Length < 3 || path[1] != ':' || path[2] != '\\' ||
            path.IndexOf(':', 2) >= 0 || path.IndexOfAny(new[] { '*', '?', '[', ']' }) >= 0 ||
            Path.GetFullPath(path) != path || new DriveInfo(Path.GetPathRoot(path)).DriveType != DriveType.Fixed)
            throw new IOException("Use a regular local folder on a fixed Windows drive.");
        for (var dir = new DirectoryInfo(path); dir != null; dir = dir.Parent)
            if (!dir.Exists || (dir.Attributes & FileAttributes.ReparsePoint) != 0)
                throw new IOException("Glass Setup requires local folders without links or cloud redirection.");
    }

    [StructLayout(LayoutKind.Sequential)]
    struct FileIdentity
    {
        public FileAttributes Attributes;
        public FileTime Created, Accessed, Written;
        public uint Volume, SizeHigh, SizeLow, Links, IndexHigh, IndexLow;

        public bool SameFile(FileIdentity other)
        {
            return Volume == other.Volume && IndexHigh == other.IndexHigh && IndexLow == other.IndexLow &&
                Created.dwHighDateTime == other.Created.dwHighDateTime && Created.dwLowDateTime == other.Created.dwLowDateTime;
        }
    }

    const uint ReadAttributes = 0x80, GenericRead = 0x80000000, Delete = 0x10000;
    const uint OpenReparsePoint = 0x00200000, BackupSemantics = 0x02000000;

    [DllImport("kernel32.dll", ExactSpelling = true, CharSet = CharSet.Unicode)]
    static extern bool CreateDirectoryW(string path, IntPtr security);

    [DllImport("kernel32.dll", ExactSpelling = true, CharSet = CharSet.Unicode)]
    static extern SafeFileHandle CreateFileW(string path, uint access, FileShare share, IntPtr security,
                                            FileMode mode, uint flags, IntPtr template);

    [DllImport("kernel32.dll")]
    static extern bool GetFileInformationByHandle(SafeFileHandle handle, out FileIdentity info);

    [DllImport("kernel32.dll")]
    static extern bool SetFileInformationByHandle(SafeFileHandle handle, int kind, ref byte disposition, uint size);

    static FileIdentity Inspect(SafeFileHandle handle, bool directory)
    {
        FileIdentity info;
        if (handle.IsInvalid || !GetFileInformationByHandle(handle, out info) ||
            (info.Attributes & FileAttributes.ReparsePoint) != 0 ||
            ((info.Attributes & FileAttributes.Directory) != 0) != directory || (!directory && info.Links != 1))
            throw new IOException("Glass Setup could not verify a local file or folder.");
        return info;
    }

    static SafeFileHandle OpenDirectory(string path, out FileIdentity identity)
    {
        var handle = CreateFileW(path, ReadAttributes, FileShare.ReadWrite, IntPtr.Zero, FileMode.Open,
                                 OpenReparsePoint | BackupSemantics, IntPtr.Zero);
        try { identity = Inspect(handle, true); return handle; }
        catch { handle.Dispose(); throw; }
    }

    static FileStream OpenRegular(string path)
    {
        var handle = CreateFileW(path, GenericRead, FileShare.Read, IntPtr.Zero, FileMode.Open, OpenReparsePoint, IntPtr.Zero);
        try { Inspect(handle, false); return new FileStream(handle, FileAccess.Read); }
        catch { handle.Dispose(); throw; }
    }

    static void RemoveOwned(string path, FileIdentity original)
    {
        // Best effort. On a replacement, sharing conflict or nonempty directory, leave it alone.
        using (var handle = CreateFileW(path, Delete | ReadAttributes, FileShare.None, IntPtr.Zero, FileMode.Open,
                                       OpenReparsePoint | BackupSemantics, IntPtr.Zero))
        {
            FileIdentity current;
            if (handle.IsInvalid || !GetFileInformationByHandle(handle, out current) ||
                (current.Attributes & FileAttributes.ReparsePoint) != 0 || !original.SameFile(current) ||
                ((current.Attributes & FileAttributes.Directory) == 0 && current.Links != 1)) return;
            const int FileDispositionInfo = 4;
            byte remove = 1;
            SetFileInformationByHandle(handle, FileDispositionInfo, ref remove, 1);
        }
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct TrustFile
    {
        public int Size;
        public string Path;
        public IntPtr Handle, Subject;
    }

    [StructLayout(LayoutKind.Sequential)]
    struct TrustData
    {
        public int Size;
        public IntPtr Policy, Client;
        public uint Ui, Revocation, Choice;
        public IntPtr File;
        public uint Action;
        public IntPtr State, Url;
        public uint Flags, Context;
        public IntPtr SignatureSettings;
    }

    [DllImport("wintrust.dll", ExactSpelling = true)]
    static extern int WinVerifyTrust(IntPtr window, ref Guid policy, ref TrustData data);

    static void VerifySignature(FileStream locked, string path)
    {
        // Authenticode over the locked executable, with no UI or network retrieval.
        locked.Position = 0;
        const uint NoUi = 2, FileChoice = 1, CacheOnly = 0x1000;
        var policy = new Guid("00AAC56B-CD44-11D0-8CC2-00C04FC295EE");
        var file = new TrustFile { Size = Marshal.SizeOf(typeof(TrustFile)), Path = path,
                                   Handle = locked.SafeFileHandle.DangerousGetHandle() };
        var data = new TrustData { Size = Marshal.SizeOf(typeof(TrustData)), Ui = NoUi, Choice = FileChoice,
                                   Flags = CacheOnly, File = Marshal.AllocHGlobal(file.Size) };
        try
        {
            Marshal.StructureToPtr(file, data.File, false);
            try
            {
                if (WinVerifyTrust(IntPtr.Zero, ref policy, ref data) != 0)
                    throw new InvalidDataException("Windows could not verify the Glass Setup signature. Obtain a trusted installer.");
            }
            finally { Marshal.DestroyStructure(data.File, typeof(TrustFile)); }
        }
        finally { Marshal.FreeHGlobal(data.File); GC.KeepAlive(locked); }
        using (var certificate = X509Certificate.CreateFromSignedFile(path))
            if (!String.Equals(certificate.GetCertHashString(), "@SIGNER@", StringComparison.OrdinalIgnoreCase))
                throw new InvalidDataException("The Glass Setup publisher does not match this release.");
    }
}
