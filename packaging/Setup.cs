// Compiled by package.ps1 with the portable archive as a resource.
using System;
using System.IO;
using System.IO.Compression;
using System.Drawing;
using System.Diagnostics;
using System.Reflection;
using System.Windows.Forms;

[assembly: AssemblyTitle("Установка ASCIIfy")]
[assembly: AssemblyProduct("ASCIIfy")]
internal static class Setup
{
    static readonly string Target = Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Programs", "ASCIIfy");
    const string Exe = "asciify.exe";

    static void Extract(string directory)
    {
        string root = Path.GetFullPath(directory) + Path.DirectorySeparatorChar;
        using (var stream = Assembly.GetExecutingAssembly().GetManifestResourceStream("portable.zip"))
        using (var zip = new ZipArchive(stream, ZipArchiveMode.Read))
        {
            foreach (var item in zip.Entries)
            {
                string name = item.FullName.Replace('\\','/');
                int slash = name.IndexOf('/');
                if (slash < 0 || item.Name.Length == 0) continue;
                string path = Path.GetFullPath(Path.Combine(root, name.Substring(slash + 1)));
                if (!path.StartsWith(root, StringComparison.OrdinalIgnoreCase))
                    throw new InvalidDataException("Ошибка пути в пакете.");
                Directory.CreateDirectory(Path.GetDirectoryName(path));
                using (var input = item.Open())
                using (var output = new FileStream(path, FileMode.CreateNew, FileAccess.Write))
                    input.CopyTo(output);
            }
        }
        if (!File.Exists(Path.Combine(root, Exe))) throw new InvalidDataException("В пакете нет ASCIIfy.");
    }

    static void Install()
    {
        string app = Path.Combine(Target, Exe);
        foreach (Process proc in Process.GetProcessesByName("asciify"))
        {
            using (proc)
            {
                try {
                    if (String.Equals(proc.MainModule.FileName, app, StringComparison.OrdinalIgnoreCase))
                        throw new IOException("Закройте ASCIIfy через «Выход» в трее и повторите установку.");
                } catch (System.ComponentModel.Win32Exception) { }
            }
        }
        Directory.CreateDirectory(Target);
        // Keep the installed executable intact until the incoming copy is complete.
        string stage = Path.Combine(Target, ".setup-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(stage);
        try
        {
            Extract(stage);
            string incoming = Path.Combine(stage, Exe);
            foreach (string file in Directory.GetFiles(stage, "*", SearchOption.AllDirectories))
            {
                if (file == incoming) continue;
                string destination = Path.Combine(Target, file.Substring(stage.Length + 1));
                Directory.CreateDirectory(Path.GetDirectoryName(destination));
                File.Copy(file, destination, true);
            }
            if (File.Exists(app)) File.Replace(incoming, app, null);
            else File.Move(incoming, app);
        }
        finally { Directory.Delete(stage, true); }
        string menu = Environment.GetFolderPath(Environment.SpecialFolder.Programs);
        Directory.CreateDirectory(menu);
        dynamic shell = Activator.CreateInstance(Type.GetTypeFromProgID("WScript.Shell"));
        dynamic link = shell.CreateShortcut(Path.Combine(menu, "ASCIIfy.lnk"));
        link.TargetPath = app;
        link.WorkingDirectory = Target;
        link.IconLocation = Path.Combine(Target, @"assets\asciify-silver.ico") + ",0";
        link.Save();
    }

    [STAThread]
    static int Main(string[] args)
    {
        if (args.Length != 0)
        {
            // Non-interactive per-user installation for release verification.
            if (args.Length == 1 && args[0] == "--install-no-launch") {
                try { Install(); return 0; }
                catch (Exception error) { Console.Error.WriteLine(error.Message); return 1; }
            }
            // Smoke-test the embedded payload without touching the actual installation.
            if (args.Length != 2 || args[0] != "--extract" || Directory.Exists(args[1])) return 2;
            try { Extract(args[1]); return 0; } catch { return 1; }
        }
        Application.EnableVisualStyles();
        using (var form = new Form())
        {
            form.Text = "Установка ASCIIfy";
            form.Icon = Icon.ExtractAssociatedIcon(Application.ExecutablePath);
            form.StartPosition = FormStartPosition.CenterScreen;
            form.FormBorderStyle = FormBorderStyle.FixedDialog;
            form.MaximizeBox = false;
            form.AutoScaleMode = AutoScaleMode.Dpi;
            form.ClientSize = new Size(480, 244);
            form.BackColor = Color.FromArgb(25, 25, 28);
            form.ForeColor = Color.WhiteSmoke;
            form.Font = new Font("Segoe UI", 10);
            var title = new Label { Text = "ASCIIfy", Left = 25, Top = 19, Width = 430, Height = 43,
                Font = new Font("Segoe UI Semibold", 23), ForeColor = Color.WhiteSmoke };
            var note = new Label { Left = 26, Top = 74, Width = 430, Height = 67,
                Text = "Живые ASCII-обои для Windows. Профили сохранятся.\n" + Target };
            var launch = new CheckBox { Text = "Запустить после установки", Checked = true,
                Left = 28, Width = 405, Top = 142 };
            var install = new Button { Text = "Установить", Left = 291, Top = 184, Width = 160, Height = 38,
                BackColor = title.ForeColor, ForeColor = form.BackColor, FlatStyle = FlatStyle.Flat };
            form.Controls.AddRange(new Control[]{title, note, launch, install});
            install.Click += delegate {
                try {
                    install.Enabled = false;
                    Install();
                    if (launch.Checked) Process.Start(Path.Combine(Target, Exe));
                    else MessageBox.Show(form, "ASCIIfy установлена. Ярлык доступен в меню «Пуск».");
                    form.Close();
                } catch (Exception error) {
                    MessageBox.Show(form, error.Message, "Установка ASCIIfy", MessageBoxButtons.OK, MessageBoxIcon.Error);
                    install.Enabled = true;
                }
            };
            form.ShowDialog();
        }
        return 0;
    }
}
