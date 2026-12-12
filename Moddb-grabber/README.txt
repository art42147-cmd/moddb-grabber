ModDB Grabber

Run: keep moddb-grabber.exe and WebView2Loader.dll in the same folder, then
double-click the exe. If no window opens, install the Microsoft Edge WebView2 Runtime.

The exe is not code-signed, so Windows SmartScreen may warn about it.

Build it yourself on Windows (Rust with the MSVC toolchain and C++ Build Tools):
    cd source
    cargo build --release
Then run target\release\moddb-grabber.exe.
