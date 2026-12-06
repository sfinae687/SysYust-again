use std::path::PathBuf;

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
    Interpreter,
    LlvmIr,
    RiscV,
}

impl TransformTarget {
    fn target(&self) -> Target {
        if self.interpreter {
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

fn main() {
    let args = Args::parse();
    let target = args.target.target();
    println!("{:?} for source file {:?}", target, args.source);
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
