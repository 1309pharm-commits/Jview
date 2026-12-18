# Windows Labor Office reader

Auto connect uses a private WebView2 profile under %LOCALAPPDATA%\DejaView\OfficeAccess. It opens only for interactive Cloudflare Access sign-in. The host uses anonymous pipes to send read, login or logout requests and receives bounded dashboard messages. Use Sign out before changing users. WebView2 Runtime and .NET Framework 4.8 are required. The helper is launched by DejaView, never by shortcut.

Build OfficeLogin.cs as a .NET Framework x64 console executable with System.Windows.Forms, System.Drawing and the net462 Microsoft.Web.WebView2.Core.dll from Microsoft.Web.WebView2 1.0.4022.49. The NuGet archive SHA256 is ee9de67e5bb9ef3a96c5689b2efc8188e2df160a0e79234c0404243782fde5fb. The host supplies CREATE_NO_WINDOW and redirects standard handles.

Place OfficeLogin.exe, Microsoft.Web.WebView2.Core.dll and the win-x64 native WebView2Loader.dll together in runtime/auto. Include the SDK license. Before building DejaView, append these three SHA256 hashes to the existing runtime manifest in that order. Use lowercase hex, two spaces and the relative path starting with auto/ per line. Set DEJAVIEW_OFFICE_MANIFEST to the absolute manifest filename. Keep the existing PC fallback hashes. Verify the final extracted runtime against the same manifest.

For a manual check, open Labor Office, choose Auto connect and complete the email sign-in. Check for a current dashboard, exit fully via the tray, reopen and confirm the reader resumes without a browser tab. Test Sign out and expired authentication separately. Never include the profile, cookies, access credentials or API keys in a release.

## Email sign-in regression check

Use an email permitted by the existing Access policy. Choose **Email → Send login code** on the Access page. The alternate Cloudflare account button can lead outside the allowed login sites. If that navigation is canceled, verify that the original email form stays open with the email hint. The completion event for a canceled request must not hide the form or cancel a subsequent OTP request. A background read should never show a login prompt by itself. Check that a failed start reports the Windows error code without disclosing a user path. A temporary sharing violation is retried up to twice with the same pinned files.

## Same-origin dashboard checks

The embedded reader navigates to the normal office home page for Access. The dedicated profile suppresses the home page's app.mjs to avoid running a second poller. Only the trusted home document can run the fixed same-origin dashboard GET. Cookies stay in WebView2. A manual redirect or 401 gets one home-page renewal attempt. A sign-in page reached in the background asks the user to sign in. The controller transfers the decompressed JSON in bounded base64url chunks over ExecuteScriptAsync. It never enables WebMessageReceived or a cookie bridge. Only the final bytes go to the normal Rust parser. Total decoded size is limited to 32 MiB.

Test a cross-site redirect into the home document, then fetch a saved dashboard over both identity and gzip transfer. Compare the bytes, including Korean text spanning chunk boundaries. Test expiration, empty, oversized, invalid content type, API 403, API 503 and offline recovery. Verify the helper cannot read the login document and that closing or signing out during a read discards the pending result. The WebView navigation number, page HTTP status, dashboard HTTP status and reader errors are reported separately. Never include the raw response, sign-in link, PIN or user profile in a diagnostic report.
