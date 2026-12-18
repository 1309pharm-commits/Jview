# Windows Labor Office reader

Auto connect uses a private WebView2 profile under %LOCALAPPDATA%\DejaView\OfficeAccess. It opens only for interactive Cloudflare Access sign-in. The host uses anonymous pipes to send read, login or logout requests and receives bounded dashboard messages. Use Sign out before changing users. WebView2 Runtime and .NET Framework 4.8 are required. The helper is launched by DejaView, never by shortcut.

Build OfficeLogin.cs as a .NET Framework x64 console executable with System.Windows.Forms, System.Drawing and the net462 Microsoft.Web.WebView2.Core.dll from Microsoft.Web.WebView2 1.0.4022.49. The NuGet archive SHA256 is ee9de67e5bb9ef3a96c5689b2efc8188e2df160a0e79234c0404243782fde5fb. The host supplies CREATE_NO_WINDOW and redirects standard handles.

Place OfficeLogin.exe, Microsoft.Web.WebView2.Core.dll and the win-x64 native WebView2Loader.dll together in runtime/auto. Include the SDK license. Before building DejaView, append these three SHA256 hashes to the existing runtime manifest in that order. Use lowercase hex, two spaces and the relative path starting with auto/ per line. Set DEJAVIEW_OFFICE_MANIFEST to the absolute manifest filename. Keep the existing PC fallback hashes. Verify the final extracted runtime against the same manifest.

For a manual check, open Labor Office, choose Auto connect and complete the email sign-in. Check for a current dashboard, exit fully via the tray, reopen and confirm the reader resumes without a browser tab. Test Sign out and expired authentication separately. Never include the profile, cookies, access credentials or API keys in a release.
