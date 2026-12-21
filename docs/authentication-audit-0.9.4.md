# RustZone 0.9.4 sign-in audit

The release candidate still needs live sign-in verification. The checks below used local processes, simulated login outcomes and compile checks. No live account was used.

## Findings and coverage

| Path | Change | Evidence |
| --- | --- | --- |
| Desktop startup | Allow a short handoff after the launcher exits. Keep monitoring while a browser page remains available. Windows and macOS can retry interactive startup with a temporary profile. | Timing and exit-code tests, plus a Linux Chromium smoke test with an exited launcher and a blank page. |
| Linux restore | Retry a quick keyring miss once when restoring an existing session. Allow Refresh to check again when the keyring was unavailable. | Simulated delayed keyring and UI recovery tests. The original reboot failure remains unconfirmed. |
| Android restore | Recognize the Android missing-session message when deciding whether to probe saved sign-in. | The previous classifier returned false for the Android message. A regression test covers both desktop and Android messages. |
| Cancellation | Discard queued MFA and interactive fallback requests after cancellation. | A UI test queues both outcomes and checks that no new login begins. |

## Native verification still needed

Use a test account on each platform. Record OS version, browser or WebView version, and the observed outcome. Keep private account data out of test reports.

1. Complete a fresh sign-in with MFA. Verify the expected courses load. Close and reopen the app.
2. Save sign-in through the normal UI, reboot, and launch again. Verify that a valid session resumes. When the provider requires MFA, complete it and check that the app returns to courses.
3. On Linux, start with a locked keyring. Unlock it and press Refresh. Check that the saved sign-in is available without re-entering the password.
4. On Windows with Edge and macOS with Chrome, test with the browser already running. Confirm the sign-in window survives startup. Close it deliberately and check that the app returns to a usable sign-in screen.
5. On Android, exercise WebView sign-in and cancellation, then relaunch after an app restart. Verify recovery with saved sign-in when the app session is missing.
6. Cancel during automatic sign-in and check that no second window opens. Sign out explicitly, restart, and confirm the account stays signed out.
