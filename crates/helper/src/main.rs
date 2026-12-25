//! macOS CEF Helper 子进程入口（Renderer / GPU / Utility / Plugin）。
//! Windows 下 CEF 复用主可执行文件，不使用此二进制。

fn main() {
    #[cfg(target_os = "macos")]
    {
        use cef::args::Args;
        use cef::library_loader::LibraryLoader;

        let exe = std::env::current_exe().expect("failed to resolve helper executable path");
        let loader = LibraryLoader::new(&exe, true);
        assert!(loader.load(), "failed to load CEF framework in helper process");

        let _ = cef::api_hash(cef::sys::CEF_API_VERSION_LAST, 0);

        let args = Args::new();
        let exit_code = cef::execute_process(Some(args.as_main_args()), None, std::ptr::null_mut());
        std::process::exit(exit_code);
    }

    #[cfg(not(target_os = "macos"))]
    {
        eprintln!("webmcp-browser-helper is only used inside macOS .app bundles.");
    }
}
