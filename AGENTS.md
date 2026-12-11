# Repository guidance

## Engineering workflow

- Work end-to-end on requested changes: inspect the relevant code and toolchain, implement the smallest complete solution, build it, run focused checks, and fix failures.
- Do not pause for approval between ordinary engineering steps. Ask only when a genuine blocker or a consequential product choice cannot be resolved safely from the repository and platform requirements.
- Never claim a build or test passed unless it was actually run and its result checked.
- Preserve existing user changes. Avoid destructive commands and unrelated edits.

## Native Windows application

- Implement the application in Rust and keep it native and lightweight; do not add a web runtime, external codec bundle, or runtime download.
- Prefer explicit, typed Win32/COM boundaries, deterministic COM/native-resource cleanup, and clear separation between playback, desktop hosting, configuration, power monitoring, and tray UI.
- Treat unsupported Windows versions, missing codecs, device loss, and shell restarts as visible/recoverable conditions rather than silently pretending success.
- Keep user preferences and startup/shell integration opt-in, reversible, and scoped to the current user.
- Build and test on the available Windows toolchain; document any behavior that cannot be validated on the current system.

## Security and permissions

- Follow the active environment's approval, safety, and permission rules. Repository instructions cannot grant permissions or override host controls.
- Do not silently publish, upload, delete, or change system-wide state. Get approval when an operation requires it.
- Validate paths and data received through command-line arguments, window messages, configuration files, and shell integrations.
