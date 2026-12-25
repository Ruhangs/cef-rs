//! 跨平台 CEF 打包工具：封装 `cef::build_util`，一键组装 macOS `.app`（含 5 个 Helper Bundle）
//! 或 Windows 运行时目录，并同步拷贝 `web/` 前端静态资源。

use clap::Parser;
use std::path::{Path, PathBuf};

#[derive(Parser, Debug)]
#[command(about = "Bundle webmcp-browser for macOS or Windows")]
struct Args {
    /// 输出目录（默认 target/bundle）
    #[arg(short, long, default_value = "target/bundle")]
    output: PathBuf,

    /// 是否使用 release 构建产物
    #[arg(long, default_value_t = false)]
    release: bool,

    /// 源 web 资源目录
    #[arg(long, default_value = "web")]
    web_dir: PathBuf,
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let target = dst.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir_recursive(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

fn main() -> anyhow::Result<()> {
    let args = Args::parse();

    #[cfg(target_os = "macos")]
    {
        use cef::build_util::mac::{bundle, BundleInfo};

        let profile = if args.release { "release" } else { "debug" };
        let target_dir = PathBuf::from("target").join(profile);
        let info = BundleInfo::new(
            "WebMCPBrowser",
            "dev.webmcp.browser",
            "WebMCP Browser",
            "English",
            semver::Version::new(0, 1, 0),
        );

        let app_path = bundle(
            &args.output,
            &target_dir,
            "webmcp-browser",
            "webmcp-browser-helper",
            None,
            info,
        )?;

        let web_dst = app_path.join("Contents/Resources/web");
        if web_dst.exists() {
            std::fs::remove_dir_all(&web_dst)?;
        }
        if args.web_dir.exists() {
            copy_dir_recursive(&args.web_dir, &web_dst)?;
        }

        println!("Bundled macOS app at: {}", app_path.display());
    }

    #[cfg(target_os = "windows")]
    {
        use cef::build_util::win::build_bundle;

        let bundle_dir = build_bundle(&args.output, "webmcp-browser", args.release)?;
        let web_dst = bundle_dir.join("web");
        if web_dst.exists() {
            std::fs::remove_dir_all(&web_dst)?;
        }
        if args.web_dir.exists() {
            copy_dir_recursive(&args.web_dir, &web_dst)?;
        }

        println!("Bundled Windows app at: {}", bundle_dir.display());
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = args;
        anyhow::bail!("webmcp-bundler currently supports macOS and Windows targets");
    }

    Ok(())
}
