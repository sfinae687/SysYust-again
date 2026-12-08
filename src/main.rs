use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Parser;

#[derive(Parser, Debug)]
#[command(name = "sysyust")]
#[command(version = "0.0.0")]
#[command(about = "The SysY2022 Compiler.", long_about = None)]
struct Args {
    #[command(flatten)]
    target: TransformTarget,

    /// SysY source file.
    #[arg(value_name = "SOURCE")]
    source: PathBuf,
}

#[derive(clap::Args, Debug)]
#[group(required = true, multiple = false)]
struct TransformTarget {
    /// Parse and dump the AST.
    #[arg(long)]
    ast: bool,

    /// Execute the source file with the interpreter.
    #[arg(long)]
    interpreter: bool,

    /// Dump LLVM IR.
    #[arg(long)]
    llvm_ir_dump: bool,

    /// Emit RISC-V assembly.
    #[arg(long)]
    riscv: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    Ast,
    Interpreter,
    LlvmIr,
    RiscV,
}

impl TransformTarget {
    fn target(&self) -> Target {
        if self.ast {
            Target::Ast
        } else if self.interpreter {
            Target::Interpreter
        } else if self.llvm_ir_dump {
            Target::LlvmIr
        } else if self.riscv {
            Target::RiscV
        } else {
            // clap 的 ArgGroup 保证了必选且互斥。
            unreachable!("exactly one target flag is required")
        }
    }
}

fn report_parse_error(source: &Path, error: sysyust_parser::ParseError) {
    for diagnostic in error.diagnostics() {
        eprintln!(
            "{}:{}:{}: {}",
            source.display(),
            diagnostic.span.start.line,
            diagnostic.span.start.column,
            diagnostic.message
        );
    }
}

fn not_implemented(target: &str, source: &Path, declaration_count: usize) -> ExitCode {
    eprintln!(
        "error: `{target}` is not implemented yet (parsed {declaration_count} top-level declaration(s) from `{}`)",
        source.display()
    );
    ExitCode::FAILURE
}

fn main() -> ExitCode {
    let args = Args::parse();
    let source = match fs::read_to_string(&args.source) {
        Ok(source) => source,
        Err(error) => {
            eprintln!("error: failed to read `{}`: {error}", args.source.display());
            return ExitCode::FAILURE;
        }
    };

    let program = match sysyust_parser::parse(&source) {
        Ok(program) => program,
        Err(error) => {
            report_parse_error(&args.source, error);
            return ExitCode::FAILURE;
        }
    };

    match args.target.target() {
        Target::Ast => {
            print!("{}", sysyust_ast::pretty::program(&program));
            ExitCode::SUCCESS
        }
        Target::Interpreter => not_implemented("interpreter", &args.source, program.unit.len()),
        Target::LlvmIr => not_implemented("LLVM IR dump", &args.source, program.unit.len()),
        Target::RiscV => not_implemented("RISC-V codegen", &args.source, program.unit.len()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Args, clap::Error> {
        Args::try_parse_from(std::iter::once("sysyust").chain(args.iter().copied()))
    }

    #[test]
    fn each_target_flag_selects_its_target() {
        assert_eq!(
            parse(&["--ast", "a.sy"]).unwrap().target.target(),
            Target::Ast
        );
        assert_eq!(
            parse(&["--interpreter", "a.sy"]).unwrap().target.target(),
            Target::Interpreter
        );
        assert_eq!(
            parse(&["--llvm-ir-dump", "a.sy"]).unwrap().target.target(),
            Target::LlvmIr
        );
        assert_eq!(
            parse(&["--riscv", "a.sy"]).unwrap().target.target(),
            Target::RiscV
        );
    }

    #[test]
    fn exactly_one_target_is_required() {
        assert!(parse(&["a.sy"]).is_err());
        assert!(parse(&["--riscv", "--interpreter", "a.sy"]).is_err());
    }

    #[test]
    fn exactly_one_source_file_is_required() {
        assert!(parse(&["--riscv"]).is_err());
        assert!(parse(&["--riscv", "a.sy", "b.sy"]).is_err());
    }
}
