//! 对官方公开用例做"只解析"回归测试。
//!
//! 默认被 ignore，因为用例不在仓库里。用法：
//!
//! ```sh
//! SYSY_TESTCASES=/path/to/公开样例与运行时库 \
//!     cargo test -p sysyust_parser --test corpus -- --ignored
//! ```
//!
//! 目录会被递归遍历，只处理 `.sy` 文件；任何语法/语义失败都会在最后汇总。

use std::fs;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};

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

fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_string()
    } else {
        "unknown panic".to_string()
    }
}

#[test]
#[ignore = "set SYSY_TESTCASES to a directory containing .sy files"]
fn parses_official_corpus() {
    let root = std::env::var("SYSY_TESTCASES")
        .expect("set SYSY_TESTCASES to the official testcase directory");
    let mut files = Vec::new();
    collect_sysy_files(Path::new(&root), &mut files);
    assert!(!files.is_empty(), "no `.sy` files found under {root}");

    // 解析错误现在通过 `ParseError` 返回；仍然捕获 panic，避免解析器内部 bug 中断整个回归。
    std::panic::set_hook(Box::new(|_| {}));

    let total = files.len();
    let mut failures = Vec::new();
    for path in files {
        let source = fs::read_to_string(&path).expect("failed to read source file");
        match catch_unwind(AssertUnwindSafe(|| sysyust_parser::parse(&source))) {
            Ok(Ok(_)) => {}
            Ok(Err(error)) => failures.push(format!("{}: parse error: {error}", path.display())),
            Err(payload) => failures.push(format!(
                "{}: semantic error: {}",
                path.display(),
                panic_message(&*payload)
            )),
        }
    }

    eprintln!(
        "parsed {total} official file(s), {} failure(s)",
        failures.len()
    );
    assert!(
        failures.is_empty(),
        "{} / {} official testcases failed:\n{}",
        failures.len(),
        total,
        failures.join("\n")
    );
}
