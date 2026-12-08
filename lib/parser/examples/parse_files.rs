//! 对给定文件/目录做"只解析"冒烟测试。
//!
//! 用法：
//! ```text
//! cargo run -p sysyust_parser --example parse_files -- <file-or-dir>...
//! ```
//!
//! 目录会被递归遍历，只处理 `.sy` 文件。语法/语义诊断统一通过 `ParseError` 报告；
//! 有任一错误时以非零状态退出。

use std::any::Any;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn collect_sysy_files(path: &Path, output: &mut Vec<PathBuf>) {
    if path.is_dir() {
        for entry in fs::read_dir(path).expect("failed to read directory") {
            collect_sysy_files(
                &entry.expect("failed to read directory entry").path(),
                output,
            );
        }
    } else if path.extension().is_some_and(|extension| extension == "sy") {
        output.push(path.to_path_buf());
    }
}

fn panic_message(payload: &(dyn Any + Send)) -> String {
    if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_string()
    } else {
        "unknown panic".to_string()
    }
}

fn main() -> ExitCode {
    // 捕获意外 panic（正常解析错误已通过 ParseError 返回），避免重复打印。
    std::panic::set_hook(Box::new(|_| {}));

    let mut files = Vec::new();
    for argument in std::env::args().skip(1) {
        collect_sysy_files(Path::new(&argument), &mut files);
    }
    if files.is_empty() {
        eprintln!("no `.sy` files given");
        return ExitCode::FAILURE;
    }

    let total = files.len();
    let mut parse_errors = 0;
    let mut panics = 0;

    for path in files {
        let source = fs::read_to_string(&path).expect("failed to read source file");
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            sysyust_parser::parse(&source)
        })) {
            Ok(Ok(_)) => {}
            Ok(Err(error)) => {
                parse_errors += 1;
                eprintln!("PARSE {}: {error}", path.display());
            }
            Err(payload) => {
                panics += 1;
                eprintln!("PANIC {}: {}", path.display(), panic_message(&*payload));
            }
        }
    }

    eprintln!("parsed {total} file(s): parse_errors={parse_errors}, panics={panics}");
    if parse_errors + panics == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
