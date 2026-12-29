// Build-Glass.ps1 compiles this launcher only after signing the setup script.
using System;
using System.Diagnostics;
using System.IO;
using System.Reflection;
using System.Security.Cryptography;
using System.Windows.Forms;

[assembly: AssemblyTitle("Glass Setup")]
[assembly: AssemblyProduct("Glass")]
[assembly: AssemblyFileVersion("@VERSION@")]
[assembly: AssemblyDescription("Glass.Desktop SHA256 @RELEASE@")]

internal static class GlassSetup
{
    [STAThread]
    static int Main()
    {
        try
        {
            if (!String.Equals(Path.GetFileName(Application.ExecutablePath), "GlassSetup.exe", StringComparison.OrdinalIgnoreCase))
                throw new InvalidDataException("Use GlassSetup.exe under its original name in the extracted release folder.");
            string folder = AppDomain.CurrentDomain.BaseDirectory;
            string script = Path.Combine(folder, "Setup-Glass.ps1");
            // Keep the exact reviewed script read-locked until its process exits.
            using (var input = File.OpenRead(script))
            using (var sha = SHA256.Create())
            {
                if (input.Length > 131072 ||
                    BitConverter.ToString(sha.ComputeHash(input)).Replace("-", "") != "@SCRIPT@")
                    throw new InvalidDataException("The setup files do not belong to this release. Extract a fresh, complete kit.");

                var start = new ProcessStartInfo {
                    FileName = Path.Combine(Environment.SystemDirectory, @"WindowsPowerShell\v1.0\powershell.exe"),
                    Arguments = "-NoProfile -NonInteractive -STA -File \"" + script +
                        "\" -ReleaseHash @RELEASE@ -Signer @SIGNER@",
                    WorkingDirectory = Environment.SystemDirectory,
                    UseShellExecute = false,
                    CreateNoWindow = true,
                    RedirectStandardError = true
                };
                using (var process = Process.Start(start))
                {
                    string details = process.StandardError.ReadToEnd();
                    process.WaitForExit();
                    if (process.ExitCode != 0)
                        throw new InvalidOperationException("Windows could not run Glass Setup. Check the publisher and your Windows PowerShell policy. " +
                            "Use a trusted release and keep the extracted files together.\n\n" +
                            details.Substring(0, Math.Min(details.Length, 800)));
                }
            }
            return 0;
        }
        catch (Exception error)
        {
            MessageBox.Show(error.Message, "Glass Setup", MessageBoxButtons.OK, MessageBoxIcon.Warning);
            return 1;
        }
    }
}
