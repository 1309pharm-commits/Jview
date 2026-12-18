// Dedicated WebView2 profile for the owner's Cloudflare Access login. No browser
// automation, JS bridge, cookie export, third-party pages or localhost listener.
// The parent requests refresh, interactive login or sign-out over private pipes.
using System;
using System.IO;
using System.Drawing;
using System.Globalization;
using System.Threading.Tasks;
using System.Windows.Forms;
using Microsoft.Web.WebView2.Core;

internal sealed class OfficeLogin : Form {
    const string OfficeHost = "zone-nexus-v2.1309pharm.workers.dev";
    const string Home = "https://" + OfficeHost + "/";
    bool loaded, renewed;
    const int Block = 196608;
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
            // Keep the normal Access login flow. The dashboard UI has its own
            // poller, so do not run its module in this dedicated reader.
            page.AddWebResourceRequestedFilter(Home + "app.mjs*",CoreWebView2WebResourceContext.Script);
            page.WebResourceRequested += (s,e) => {
                if (new Uri(e.Request.Uri).GetLeftPart(UriPartial.Path) == Home + "app.mjs")
                    e.Response = env.CreateWebResourceResponse(null,204,"No Content","Cache-Control: no-store");
            };
            page.NavigationStarting += CheckNavigation;
            page.NavigationCompleted += Complete;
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
           (uri.AbsolutePath == "/" || uri.AbsolutePath.StartsWith("/cdn-cgi/access/",StringComparison.Ordinal)));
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
        loaded = false;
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
        if (uri.AbsolutePath == "/") {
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
        next = status == "LOGIN" || status == "ORIGIN" || status == "LIMIT"
             ? DateTime.MaxValue : DateTime.UtcNow.AddSeconds(30);
        if (status != null) Status(status);
    }

    bool AtHome() {
        Uri current;
        return Allowed(page.Source) && Uri.TryCreate(page.Source,UriKind.Absolute,out current)
            && current.Host == OfficeHost && current.AbsolutePath == "/";
    }

    void Complete(object sender, CoreWebView2NavigationCompletedEventArgs e) {
        if (closing || !busy || pendingNavigation != e.NavigationId) return;
        pendingNavigation = null;
        int code = e.HttpStatusCode;
        if (code >= 400) { Finish("PAGE:" + code); return; }
        if (!e.IsSuccess) { Finish("NAV:" + (int)e.WebErrorStatus); return; }
        if (AtHome() && code == 200) {
            loaded = true;
            Fetch();
            return;
        }
        Uri current;
        if (!interactive && Uri.TryCreate(page.Source,UriKind.Absolute,out current) && Access(current))
            Finish("LOGIN");
    }

    void Read(bool login) {
        generation++;
        pendingNavigation = null;
        busy = true;
        interactive = login;
        renewed = false;
        deadline = DateTime.UtcNow.AddSeconds(25);
        if (!login && loaded && AtHome()) Fetch();
        else page.Navigate(Home);
    }

    // The origin check is repeated inside each script because navigation
    // can race ExecuteScriptAsync. No arbitrary URLs, page messages or cookies.
    const string Guard = "if (location.origin !== 'https://" + OfficeHost +
        "' || location.pathname !== '/' || window !== top) return 'ORIGIN';";
    const string BeginFetch = @"(()=>{
        const state = window.__dvOfficeRead = {status:'WAIT',parts:[]};
        (async()=>{
            try {
                const r = await fetch('/api/dashboard',{method:'GET',mode:'same-origin',
                    credentials:'same-origin',cache:'no-store',redirect:'manual',
                    signal:AbortSignal.timeout(18000)});
                if (r.type==='opaqueredirect' || r.status===401) return 'LOGIN';
                if (r.status!==200) return 'API:'+r.status;
                if ((r.headers.get('content-type')||'').split(';')[0].trim().toLowerCase()!=='application/json')
                    return 'FORMAT';
                if (!r.body) return 'EMPTY';
                const stream=r.body.getReader(), block=new Uint8Array(196608);
                let total=0, used=0, prefix='';
                function flush() {
                    let raw='';
                    for(let n=0;n<used;n+=16384)
                        raw+=String.fromCharCode(...block.subarray(n,Math.min(used,n+16384)));
                    state.parts.push(btoa(raw).replaceAll('+','-').replaceAll('/','_').replaceAll('=',''));
                    used=0;
                }
                for(;;) {
                    const {done,value}=await stream.read();
                    if(done)break;
                    total+=value.length;
                    if(total>33554432){stream.cancel().catch(()=>{});return 'LIMIT'}
                    if(prefix.length<64)prefix+=String.fromCharCode(...value.subarray(0,64-prefix.length));
                    for(let i=0;i<value.length;) {
                        const n=Math.min(block.length-used,value.length-i);
                        block.set(value.subarray(i,i+n),used);used+=n;i+=n;
                        if(used===block.length)flush();
                    }
                }
                if(!total)return 'EMPTY';
                if(!prefix.trimStart().startsWith('{'))return 'FORMAT';
                if(used)flush();
                return 'SIZE:'+total;
            }catch(e){return e.name==='TimeoutError'?'TIMEOUT':'FETCH'}
        })().then(result=>{state.status=result;});
        return 'START';
    })()";

    async Task<string> Script(string expression) {
        string value = await page.ExecuteScriptAsync("(()=>{" + Guard + "return " + expression + ";})()");
        // Only simple ASCII status strings and base64url chunks are returned.
        if (value == null || value.Length < 2 || value[0] != '"' || value[value.Length-1] != '"')
            throw new InvalidDataException();
        return value.Substring(1,value.Length-2);
    }

    bool Current(long ticket) {
        return !closing && busy && generation == ticket && loaded && AtHome();
    }

    static bool Number(string s,string prefix,int min,int max,out int n) {
        n=0;
        return s.StartsWith(prefix,StringComparison.Ordinal) &&
            int.TryParse(s.Substring(prefix.Length),NumberStyles.None,CultureInfo.InvariantCulture,out n)
            && n>=min && n<=max;
    }

    async void Fetch() {
        long ticket = ++generation;
        deadline = DateTime.UtcNow.AddSeconds(25);
        try {
            if (!Current(ticket)) return;
            string state = await Script(BeginFetch);
            if (!Current(ticket)) return;
            if (state!="START") { Finish("SCRIPT"); return; }
            do {
                await Task.Delay(120);
                if (!Current(ticket)) return;
                state = await Script("window.__dvOfficeRead.status");
                if (!Current(ticket)) return;
            } while (state=="WAIT");
            if (state=="LOGIN") {
                loaded=false;
                if (renewed) { Finish("LOGIN"); return; }
                renewed=true;
                deadline=DateTime.UtcNow.AddSeconds(25);
                page.Navigate(Home);
                return;
            }
            int size;
            if (!Number(state,"SIZE:",1,Limit,out size)) {
                int code;
                if (Number(state,"API:",100,599,out code)) {
                    if (code==403) loaded=false;
                    Finish("API:"+code);
                } else {
                    loaded=false;
                    switch(state) {
                        case "FORMAT": case "EMPTY": case "LIMIT": case "FETCH": case "TIMEOUT":
                            Finish(state); break;
                        default: Finish("SCRIPT"); break;
                    }
                }
                return;
            }
            byte[] result = new byte[size];
            for (int offset=0; offset<size; offset+=Block) {
                string part = await Script("window.__dvOfficeRead.parts["+(offset/Block)+"]");
                if (!Current(ticket)) return;
                int expected = Math.Min(Block,size-offset);
                if (part.Length != (expected*8+5)/6) throw new InvalidDataException();
                byte[] bytes = Convert.FromBase64String(part.Replace('-','+').Replace('_','/').PadRight((part.Length+3)/4*4,'='));
                if (bytes.Length!=expected) throw new InvalidDataException();
                Buffer.BlockCopy(bytes,0,result,offset,expected);
            }
            if (result[0] != (byte)'{' && result[0] != 32 && result[0] != 10 && result[0] != 13 && result[0] != 9)
                throw new InvalidDataException();
            Finish(null);
            Send(result);
        } catch (Exception) {
            if (!closing && ticket==generation && busy) { loaded=false; Finish("SCRIPT"); }
        }
    }
}
