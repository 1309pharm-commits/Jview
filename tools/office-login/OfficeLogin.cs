// Dedicated WebView2 profile for the owner's Cloudflare Access login. No browser
// automation, JS bridge, cookie export, third-party pages or localhost listener.
// The parent requests refresh, interactive login or sign-out over private pipes.
using System;
using System.IO;
using System.Drawing;
using System.Threading.Tasks;
using System.Windows.Forms;
using Microsoft.Web.WebView2.Core;

internal sealed class OfficeLogin : Form {
    const string OfficeHost = "zone-nexus-v2.1309pharm.workers.dev";
    const string Dashboard = "https://" + OfficeHost + "/api/dashboard";
    const int Limit = 32 * 1024 * 1024;
    readonly Stream output = Console.OpenStandardOutput();
    readonly Timer timer = new Timer { Interval = 1000 };
    CoreWebView2Controller controller;
    CoreWebView2 page;
    bool interactive, busy, closing;
    long generation;
    ulong? pendingNavigation;
    string accessHost;
    const string CodeHint = "Email → Send login code → 메일로 받은 코드 입력";
    void EmailHint(bool blocked) {
        origin.ForeColor = blocked ? Color.Gold : Color.White;
        origin.Text = "Cloudflare Access    ·    " + accessHost + Environment.NewLine +
            (blocked ? "이 창에서는 이메일 인증을 이용하세요.  " : "") + CodeHint;
    }
    DateTime deadline, next;
    readonly Label origin = new Label {
        Dock = DockStyle.Top, Height = 68, Padding = new Padding(10),
        BackColor = Color.FromArgb(23,28,32), ForeColor = Color.White
    };

    [STAThread]
    static void Main() {
        Application.EnableVisualStyles();
        Application.SetCompatibleTextRenderingDefault(false);
        using (var window = new OfficeLogin()) {
            var handle = window.Handle;
            window.BeginInvoke(new Action(window.StartReader));
            Application.Run();
        }
    }

    OfficeLogin() {
        Text = "DejaView  /  Labor Office  ·  Cloudflare Access";
        ClientSize = new Size(820, 740);
        MinimumSize = new Size(510, 490);
        StartPosition = FormStartPosition.CenterScreen;
        Controls.Add(origin);
        Resize += delegate { Fit(); };
        FormClosing += (s,e) => {
            if (!closing && e.CloseReason == CloseReason.UserClosing) {
                e.Cancel = true;
                CancelLogin();
            }
        };
        timer.Tick += delegate {
            if (closing || page == null) return;
            DateTime now = DateTime.UtcNow;
            if (busy && now >= deadline) CancelLogin();
            else if (!busy && now >= next) Read(false);
        };
    }

    void Fit() {
        if (controller != null && !closing)
            controller.Bounds = new Rectangle(0,origin.Height,ClientSize.Width,
                Math.Max(1,ClientSize.Height-origin.Height));
    }

    void Quit() {
        if (closing) return;
        closing = true;
        timer.Stop();
        generation++;
        if (controller != null) controller.Close();
        Application.ExitThread();
    }

    void Send(byte[] bytes) {
        if (closing) return;
        try {
            var size = BitConverter.GetBytes(bytes.Length);
            output.Write(size,0,size.Length);
            output.Write(bytes,0,bytes.Length);
            output.Flush();
        } catch (IOException) { Quit(); }
    }

    void Status(string name) { Send(System.Text.Encoding.ASCII.GetBytes(name)); }

    async void StartReader() {
        try {
            string folder = Path.Combine(Environment.GetFolderPath(
                Environment.SpecialFolder.LocalApplicationData),"DejaView","OfficeAccess");
            var env = await CoreWebView2Environment.CreateAsync(null,folder);
            controller = await env.CreateCoreWebView2ControllerAsync(Handle);
            controller.IsVisible = false;
            Fit();
            page = controller.CoreWebView2;
            page.Settings.AreDevToolsEnabled = false;
            page.Settings.AreHostObjectsAllowed = false;
            page.Settings.IsWebMessageEnabled = false;
            page.Settings.IsPasswordAutosaveEnabled = false;
            page.Settings.IsGeneralAutofillEnabled = false;
            page.Settings.AreDefaultContextMenusEnabled = false;
            page.NewWindowRequested += (s,e) => {
                e.Handled = true;
                if (busy && interactive && Visible) EmailHint(true);
            };
            page.DownloadStarting += (s,e) => { e.Cancel = true; };
            page.PermissionRequested += (s,e) => { e.State = CoreWebView2PermissionState.Deny; };
            page.NavigationStarting += CheckNavigation;
            page.NavigationCompleted += (s,e) => {
                // Canceled navigations complete too. Ignore those and older redirects.
                if (closing || !busy || pendingNavigation != e.NavigationId) return;
                pendingNavigation = null;
                if (!e.IsSuccess) { Finish("NETWORK"); return; }
                // A still-valid global Access session can redirect silently.
                Uri current;
                if (!interactive && Uri.TryCreate(page.Source,UriKind.Absolute,out current) && Access(current))
                    Finish("LOGIN");
            };
            page.WebResourceResponseReceived += Response;
            page.ProcessFailed += (s,e) => { Status("ENGINE"); Quit(); };
            while (!closing) {
                string cmd = await Task.Run(() => Console.ReadLine());
                if (cmd == null || cmd == "quit") break;
                if (cmd == "logout") {
                    timer.Stop();
                    generation++;
                    busy = false;
                    page.Stop();
                    Hide();
                    await page.Profile.ClearBrowsingDataAsync(CoreWebView2BrowsingDataKinds.AllProfile);
                    Status("CLEARED");
                    break;
                }
                if (cmd == "login" || cmd == "read") {
                    if (!busy) Read(cmd == "login");
                    else if (cmd == "login") {
                        interactive = true;
                        deadline = DateTime.UtcNow.AddMinutes(5);
                        if (Visible) Activate();
                    }
                    timer.Start();
                }
            }
        } catch (Exception) { Status("ENGINE"); }
        finally { Quit(); }
    }

    static bool Access(Uri uri) {
        return uri.Host.EndsWith(".cloudflareaccess.com", StringComparison.OrdinalIgnoreCase);
    }

    internal static bool Allowed(string url) {
        Uri uri;
        if (!Uri.TryCreate(url,UriKind.Absolute,out uri) || uri.Scheme != "https" ||
            !uri.IsDefaultPort || uri.UserInfo.Length != 0) return false;
        return Access(uri) || (uri.Host == OfficeHost &&
           (uri.AbsolutePath == "/api/dashboard" || uri.AbsolutePath.StartsWith("/cdn-cgi/access/",StringComparison.Ordinal)));
    }

    void CheckNavigation(object sender, CoreWebView2NavigationStartingEventArgs e) {
        if (closing || !busy || !Allowed(e.Uri)) {
            e.Cancel = true;
            if (busy && !closing) {
                if (interactive && Visible && accessHost != null) {
                    // Leave the existing Access form usable when its alternative
                    // identity provider navigates out of the allowed origins.
                    if (pendingNavigation == e.NavigationId) pendingNavigation = null;
                    EmailHint(true);
                    deadline = DateTime.UtcNow.AddMinutes(5);
                } else Finish("ORIGIN");
            }
            return;
        }
        pendingNavigation = e.NavigationId;
        Uri uri = new Uri(e.Uri);
        if (Access(uri)) {
            if (!interactive) return;
            deadline = DateTime.UtcNow.AddMinutes(5);
            accessHost = uri.Host;
            EmailHint(false);
            Show();
            controller.IsVisible = true;
            Activate();
            Fit();
            return;
        }
        if (uri.AbsolutePath == "/api/dashboard") {
            deadline = DateTime.UtcNow.AddSeconds(25);
            controller.IsVisible = false;
            Hide();
        }
    }

    void CancelLogin() {
        bool prompt = Visible;
        Finish(prompt ? "LOGIN" : "TIMEOUT");
        page.Stop();
    }

    void Finish(string status) {
        busy = false;
        pendingNavigation = null;
        accessHost = null;
        interactive = false;
        generation++;
        controller.IsVisible = false;
        Hide();
        next = status == null || status == "NETWORK" || status == "TIMEOUT"
             ? DateTime.UtcNow.AddSeconds(30) : DateTime.MaxValue;
        if (status != null) Status(status);
    }

    void Read(bool login) {
        generation++;
        pendingNavigation = null;
        busy = true;
        interactive = login;
        deadline = DateTime.UtcNow.AddSeconds(25);
        page.Navigate(Dashboard);
    }

    async void Response(object sender, CoreWebView2WebResourceResponseReceivedEventArgs e) {
        if (!busy || closing || e.Request.Uri != Dashboard || e.Request.Method != "GET") return;
        long ticket = generation;
        try {
            int code = e.Response.StatusCode;
            if (code >= 300 && code < 400) return;
            if (code == 401 || code == 403) { Finish("LOGIN"); return; }
            if (code != 200) { Finish("NETWORK"); return; }
            string type = e.Response.Headers.GetHeader("Content-Type").Split(';')[0].Trim();
            if (!String.Equals(type,"application/json",StringComparison.OrdinalIgnoreCase)) {
                Finish("FORMAT"); return;
            }
            using (var body = await e.Response.GetContentAsync())
            using (var result = new MemoryStream()) {
                byte[] block = new byte[32768];
                if (body == null) throw new IOException();
                int count;
                while ((count = body.Read(block,0,block.Length)) > 0) {
                    if (result.Length + count > Limit) throw new IOException();
                    result.Write(block,0,count);
                }
                if (ticket != generation || !busy || closing) return;
                if (result.Length == 0) { Finish("FORMAT"); return; }
                Finish(null);
                Send(result.ToArray());
            }
        } catch (Exception) {
            if (!closing && ticket == generation) Finish("NETWORK");
        }
    }
}
