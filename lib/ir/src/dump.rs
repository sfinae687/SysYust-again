//! LLVM 语法 dump。
//!
//! 主 dump 输出 LLVM 15+ opaque pointer 语法；内部基本块参数在打印时降级为 phi。
//! 格式规范见 `docs/ir-architecture.md` 的“Dump：LLVM 语法”一节。实现要点：
//!
//! - 全局对象初始化器按数组维度重新嵌套（IR 内部是行优先平铺叶子）；
//! - `Compare` 的内部结果是 `i32`，打印时按使用场景插入 `zext i1 ... to i32`，
//!   或把普通 `i32` 条件降成 `icmp ne i32 %v, 0`；
//! - 同一前驱到同一目标块的多条边会插入合成中转块，保证 phi 的 predecessor
//!   标签唯一（LLVM 要求 phi 每个前驱只出现一次）；
//! - 输出完全确定：值名来自 `ValueId`，块标签来自生成顺序，全局/函数按 arena 顺序，
//!   行尾统一为 `\n`，不打印源码变量名或调试信息。

use std::collections::{HashMap, HashSet};
use std::fmt::Write;

use crate::id::{BlockId, ValueId};
use crate::model::{
    Constant, Function, Global, Instruction, Module, Terminator, ValueData, ValueKind,
};
use crate::ty::{Type, TypeId};

/// 输出整个模块的 LLVM 文本。
pub fn dump_module(module: &Module) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "target datalayout = \"{}\"",
        module.data_layout.datalayout_string()
    );
    if !module.globals.is_empty() {
        out.push('\n');
        for global in &module.globals {
            write_global(module, global, &mut out);
        }
    }
    for function in &module.functions {
        out.push('\n');
        write_function(module, function, &mut out);
    }
    out
}

// -- 全局对象 -------------------------------------------------------------

fn write_global(module: &Module, global: &Global, out: &mut String) {
    let keyword = if global.is_const {
        "constant"
    } else {
        "global"
    };
    let ty_text = module.types.llvm_type(global.ty);
    let leaf_count = module.types.leaf_count(global.ty);
    // 强制规范化：Zero，或（长度正确的）Leaves 全为零，都打印 zeroinitializer。
    let init = if global.init.is_zero(leaf_count) {
        "zeroinitializer".to_string()
    } else {
        let leaves = global.init.leaves().unwrap_or(&[]);
        let mut cursor = LeafCursor::new(leaves);
        aggregate_text(module, global.ty, &mut cursor)
    };
    let align = module.align_of(global.ty).unwrap_or(1);
    let _ = writeln!(
        out,
        "@{} = {keyword} {ty_text} {init}, align {align}",
        global.name
    );
}

/// 行优先叶子游标：`GlobalInit::Leaves` 是平铺的，打印时按类型重新嵌套。
struct LeafCursor<'a> {
    leaves: &'a [Constant],
    index: usize,
}

impl<'a> LeafCursor<'a> {
    fn new(leaves: &'a [Constant]) -> Self {
        Self { leaves, index: 0 }
    }

    fn next(&mut self) -> Constant {
        // 长度不匹配属于非法 IR；这里用零叶子兜底，保证 dump 不 panic。
        let leaf = self
            .leaves
            .get(self.index)
            .copied()
            .unwrap_or(Constant::Int(0));
        self.index += 1;
        leaf
    }
}

/// 把一个初始化器按 `ty` 的数组维度嵌套打印成 LLVM aggregate 常量。
fn aggregate_text(module: &Module, ty: TypeId, cursor: &mut LeafCursor<'_>) -> String {
    match module.types.try_get(ty) {
        Some(Type::Array(element, len)) => {
            let element_ty = module.types.llvm_type(*element);
            let elements = (0..*len)
                .map(|_| format!("{element_ty} {}", aggregate_text(module, *element, cursor)))
                .collect::<Vec<_>>();
            format!("[{}]", elements.join(", "))
        }
        // 标量叶子（或非法类型）：直接打印一个常量。
        _ => constant_text(cursor.next()),
    }
}

fn constant_text(value: Constant) -> String {
    match value {
        Constant::Int(value) => value.to_string(),
        Constant::Float(value) => float_text(value),
    }
}

/// `f32` 常量的 LLVM 文本。
///
/// 规则（见设计文档）：
/// 1. 有限值取最短 round-trip 十进制文本；
/// 2. LLVM 的十进制浮点字面量必须带小数点；
/// 3. 非有限值（inf/-inf/NaN）打印 64 位 double 位模式的 hex 字面量。
pub(crate) fn float_text(value: f32) -> String {
    if !value.is_finite() {
        // LLVM 的 hex 浮点是 64 位 double 位模式，而不是 f32 位模式。
        return format!("0x{:016X}", (value as f64).to_bits());
    }
    let negative = value.is_sign_negative();
    if value == 0.0 {
        return if negative { "-0.0" } else { "0.0" }.to_string();
    }

    // `{:e}` 给出最短 round-trip 的十进制数字与指数，形如 "1e20"、"1.5e0"、"1e-5"。
    let scientific = format!("{:e}", value);
    let (mantissa, exponent) = match scientific.split_once('e') {
        Some((mantissa, exponent)) => (mantissa, exponent.parse::<i32>().unwrap_or(0)),
        None => (scientific.as_str(), 0),
    };
    let mantissa = mantissa.strip_prefix('-').unwrap_or(mantissa);
    let digits = mantissa.replace('.', "");
    let digits = digits.as_str();

    // 十进制指数：value = digits[0].digits[1..] * 10^exponent。
    // 普通写法在 [-4, 15] 内更易读（也是常见工具的行为），其余用科学计数法。
    let body = if (-4..=15).contains(&exponent) {
        let point = exponent + 1; // 小数点前的数字个数
        if point <= 0 {
            format!("0.{}{digits}", "0".repeat((-point) as usize))
        } else if point as usize >= digits.len() {
            format!("{digits}{}.0", "0".repeat(point as usize - digits.len()))
        } else {
            let point = point as usize;
            format!("{}.{}", &digits[..point], &digits[point..])
        }
    } else {
        let mut fraction = String::new();
        if digits.len() > 1 {
            fraction.push_str(&digits[1..]);
        } else {
            fraction.push('0');
        }
        format!("{}.{fraction}e{exponent}", &digits[..1])
    };
    if negative {
        format!("-{body}")
    } else {
        body
    }
}

// -- 函数 -----------------------------------------------------------------

fn write_function(module: &Module, function: &Function, out: &mut String) {
    let return_type = module.types.llvm_type(function.signature.ret);
    if function.is_declaration {
        // 声明只打印参数类型，不打印参数名。
        let params = function
            .signature
            .params
            .iter()
            .map(|ty| module.types.llvm_type(*ty))
            .collect::<Vec<_>>()
            .join(", ");
        let _ = writeln!(out, "declare {return_type} @{}({params})", function.name);
        return;
    }

    let params = function
        .signature
        .params
        .iter()
        .enumerate()
        .map(|(index, ty)| {
            let value = function
                .params
                .get(index)
                .copied()
                .unwrap_or_else(|| ValueId::new(index as u32));
            format!("{} %{}", module.types.llvm_type(*ty), value.raw())
        })
        .collect::<Vec<_>>()
        .join(", ");
    let _ = writeln!(out, "define {return_type} @{}({params}) {{", function.name);

    let dumper = FunctionDumper::new(module, function);
    for index in 0..function.blocks.len() {
        dumper.write_block(out, index);
    }
    let _ = writeln!(out, "}}");
}

/// 一条 CFG 边：目标块、传给目标块参数的实参、以及 phi 里的 predecessor 标签。
#[derive(Clone, Debug)]
struct EdgeInfo {
    target: BlockId,
    args: Vec<ValueId>,
    pred_label: String,
}

/// 降级后的 terminator（实参已被吸收进目标块入口的 phi）。
#[derive(Clone, Debug)]
enum LoweredTerm {
    Jump(BlockId),
    Branch {
        cond: ValueId,
        then_bb: BlockId,
        else_bb: BlockId,
        /// 若 else 边因“同一前驱多条边”被重定向，这里是合成中转块的标签。
        else_synth: Option<String>,
    },
    Return(Option<ValueId>),
    /// 非法 IR：块没有 terminator。dump 不 panic，只是不打印终结指令。
    Unterminated,
}

/// 为重复边生成的合成中转块：只有一条 `br label %target`。
#[derive(Clone, Debug)]
struct SynthBlock {
    label: String,
    target: BlockId,
}

/// 一次函数打印所需的预计算信息。
struct FunctionDumper<'a> {
    module: &'a Module,
    function: &'a Function,
    values: &'a [ValueData],
    block_labels: Vec<String>,
    /// `results[block][instruction]` = 该指令的结果 `ValueId`（无结果时为 None）。
    results: Vec<Vec<Option<ValueId>>>,
    /// 每个真实块的出边（把实参带到 phi 的 predecessor 标签）。
    edges: Vec<Vec<EdgeInfo>>,
    lowered_terms: Vec<LoweredTerm>,
    /// 每个真实块后面要打印的合成中转块。
    synth_after: Vec<Option<SynthBlock>>,
    compare_values: HashSet<ValueId>,
    /// 作为普通 `i32` 使用、需要 `zext i1 ... to i32` 的 Compare 结果。
    zext_needed: HashSet<ValueId>,
    /// 普通 `i32` 分支条件被用了几次（用于给 `%nz` 值起唯一名字）。
    nz_uses: HashMap<ValueId, usize>,
}

impl<'a> FunctionDumper<'a> {
    fn new(module: &'a Module, function: &'a Function) -> Self {
        let uses = analyze_uses(module, function);
        let block_count = function.blocks.len();
        let block_labels = (0..block_count)
            .map(|index| {
                if index == 0 {
                    "entry".to_string()
                } else {
                    format!("bb{index}")
                }
            })
            .collect::<Vec<_>>();

        // 建立 InstructionId -> 结果 ValueId 的映射。
        let mut results = function
            .blocks
            .iter()
            .map(|block| vec![None; block.instructions.len()])
            .collect::<Vec<_>>();
        for (index, data) in function.values.iter().enumerate() {
            if let ValueKind::Instruction(id) = &data.kind {
                if let Some(slot) = results
                    .get_mut(id.block.index())
                    .and_then(|row| row.get_mut(id.index as usize))
                {
                    *slot = Some(ValueId::new(index as u32));
                }
            }
        }

        let mut synth_count = 0usize;
        let mut synth_after: Vec<Option<SynthBlock>> = vec![None; block_count];
        let mut edges: Vec<Vec<EdgeInfo>> = Vec::with_capacity(block_count);
        let mut lowered_terms: Vec<LoweredTerm> = Vec::with_capacity(block_count);
        for (index, block) in function.blocks.iter().enumerate() {
            let label = block_labels[index].clone();
            match &block.terminator {
                None => {
                    edges.push(Vec::new());
                    lowered_terms.push(LoweredTerm::Unterminated);
                }
                Some(Terminator::Jump { target, args }) => {
                    edges.push(vec![EdgeInfo {
                        target: *target,
                        args: args.clone(),
                        pred_label: label,
                    }]);
                    lowered_terms.push(LoweredTerm::Jump(*target));
                }
                Some(Terminator::Branch {
                    cond,
                    then_bb,
                    then_args,
                    else_bb,
                    else_args,
                }) => {
                    let mut else_pred_label = label.clone();
                    let mut else_synth = None;
                    // LLVM 的 phi 要求每个 predecessor 只出现一次。同一前驱到同一
                    // 目标块有多条边（then/else 指向同一块）时，把 else 边改道到
                    // 一个合成中转块，保证 phi 的 pred label 唯一。
                    if then_bb == else_bb && needs_split(function, *else_bb) {
                        let synth_label = format!("bb{}", block_count + synth_count);
                        synth_count += 1;
                        synth_after[index] = Some(SynthBlock {
                            label: synth_label.clone(),
                            target: *else_bb,
                        });
                        else_pred_label = synth_label.clone();
                        else_synth = Some(synth_label);
                    }
                    edges.push(vec![
                        EdgeInfo {
                            target: *then_bb,
                            args: then_args.clone(),
                            pred_label: label,
                        },
                        EdgeInfo {
                            target: *else_bb,
                            args: else_args.clone(),
                            pred_label: else_pred_label,
                        },
                    ]);
                    lowered_terms.push(LoweredTerm::Branch {
                        cond: *cond,
                        then_bb: *then_bb,
                        else_bb: *else_bb,
                        else_synth,
                    });
                }
                Some(Terminator::Return(value)) => {
                    edges.push(Vec::new());
                    lowered_terms.push(LoweredTerm::Return(*value));
                }
            }
        }

        Self {
            module,
            function,
            values: &function.values,
            block_labels,
            results,
            edges,
            lowered_terms,
            synth_after,
            compare_values: uses.compare_values,
            zext_needed: uses.zext_needed,
            nz_uses: uses.nz_uses,
        }
    }

    // -- 查询辅助 ---------------------------------------------------------

    fn value_data(&self, value: ValueId) -> Option<&'a ValueData> {
        self.values.get(value.index())
    }

    fn value_type(&self, value: ValueId) -> TypeId {
        self.value_data(value)
            .map(|data| data.ty)
            // 非法 IR 兜底：不 panic。
            .unwrap_or(TypeId::I32)
    }

    fn is_i32(&self, ty: TypeId) -> bool {
        self.module.types.is_i32(ty)
    }

    /// 块标签：真实块按生成顺序 `entry`/`bbN`，合成中转块也使用 `bbN`。
    fn label_of(&self, block: BlockId) -> String {
        self.block_labels
            .get(block.index())
            .cloned()
            .unwrap_or_else(|| format!("bb{}", block.raw()))
    }

    /// SSA 值文本（`%N` / `@name` / 常量）。
    fn value_text(&self, value: ValueId) -> String {
        match self.value_data(value).map(|data| &data.kind) {
            Some(ValueKind::Constant(Constant::Int(value))) => value.to_string(),
            Some(ValueKind::Constant(Constant::Float(value))) => float_text(*value),
            Some(ValueKind::Global(global)) => self
                .module
                .global(*global)
                .map(|global| format!("@{}", global.name))
                .unwrap_or_else(|| "<invalid-global>".to_string()),
            Some(ValueKind::Function(function)) => self
                .module
                .function(*function)
                .map(|function| format!("@{}", function.name))
                .unwrap_or_else(|| "<invalid-function>".to_string()),
            _ => format!("%{}", value.raw()),
        }
    }

    /// 标量操作数文本；`i32` 位置的 Compare 结果改用 `%z`（i1 的 `zext`）。
    fn scalar_text(&self, value: ValueId, is_i32: bool) -> String {
        if is_i32 && self.zext_needed.contains(&value) {
            format!("%z{}", value.raw())
        } else {
            self.value_text(value)
        }
    }

    /// 普通 `i32` 分支条件降级后的 `%nz` 名字。
    ///
    /// 同一个值可能在不同块里被用作分支条件；`%nz` 在各自块内定义，因此用块号
    /// 区分名字，避免同一函数内重复定义 SSA 名。
    fn nz_name(&self, cond: ValueId, block_index: usize) -> String {
        match self.nz_uses.get(&cond) {
            Some(1) => format!("%nz{}", cond.raw()),
            _ => format!("%nz{}_{}", cond.raw(), block_index),
        }
    }

    // -- 基本块 -----------------------------------------------------------

    /// 目标块每个参数从各前驱边收到的 incoming 值。
    fn phi_incoming(&self, target: BlockId) -> Vec<Vec<(ValueId, String)>> {
        let Some(block) = self.function.blocks.get(target.index()) else {
            return Vec::new();
        };
        let mut incoming = vec![Vec::new(); block.params.len()];
        for block_edges in &self.edges {
            for edge in block_edges {
                if edge.target == target && edge.args.len() == block.params.len() {
                    for (slot, arg) in incoming.iter_mut().zip(edge.args.iter()) {
                        slot.push((*arg, edge.pred_label.clone()));
                    }
                }
            }
        }
        incoming
    }

    fn write_block(&self, out: &mut String, index: usize) {
        let Some(block) = self.function.blocks.get(index) else {
            return;
        };
        if index > 0 {
            out.push('\n');
        }
        let _ = writeln!(out, "{}:", self.block_labels[index]);

        // 块参数在块入口降级为 phi。
        let incoming = self.phi_incoming(BlockId::new(index as u32));
        for (param, incoming) in block.params.iter().zip(incoming.iter()) {
            let ty = self.value_type(*param);
            let is_i32 = self.is_i32(ty);
            let entries = incoming
                .iter()
                .map(|(arg, pred_label)| {
                    format!("[ {}, %{} ]", self.scalar_text(*arg, is_i32), pred_label)
                })
                .collect::<Vec<_>>()
                .join(", ");
            let _ = writeln!(
                out,
                "  %{} = phi {} {}",
                param.raw(),
                self.module.types.llvm_type(ty),
                entries
            );
        }

        for (inst_index, inst) in block.instructions.iter().enumerate() {
            self.write_instruction(out, index, inst_index, inst);
        }

        // Branch cond 是普通 i32 值时，在终结指令前插入 `icmp ne i32 %v, 0`。
        if let Some(LoweredTerm::Branch { cond, .. }) = self.lowered_terms.get(index) {
            if !self.compare_values.contains(cond) {
                let _ = writeln!(
                    out,
                    "  {} = icmp ne i32 {}, 0",
                    self.nz_name(*cond, index),
                    self.value_text(*cond)
                );
            }
        }

        match self.lowered_terms.get(index) {
            Some(LoweredTerm::Jump(target)) => {
                let _ = writeln!(out, "  br label %{}", self.label_of(*target));
            }
            Some(LoweredTerm::Branch {
                cond,
                then_bb,
                else_bb,
                else_synth,
            }) => {
                // Compare 结果直接作为 i1 分支条件；其他 i32 值走 `%nz`。
                let cond_text = if self.compare_values.contains(cond) {
                    format!("%{}", cond.raw())
                } else {
                    self.nz_name(*cond, index)
                };
                let then_label = self.label_of(*then_bb);
                let else_label = else_synth
                    .clone()
                    .unwrap_or_else(|| self.label_of(*else_bb));
                let _ = writeln!(
                    out,
                    "  br i1 {}, label %{}, label %{}",
                    cond_text, then_label, else_label
                );
            }
            Some(LoweredTerm::Return(None)) => {
                let _ = writeln!(out, "  ret void");
            }
            Some(LoweredTerm::Return(Some(value))) => {
                let ret = self.function.signature.ret;
                let is_i32 = self.is_i32(ret);
                let _ = writeln!(
                    out,
                    "  ret {} {}",
                    self.module.types.llvm_type(ret),
                    self.scalar_text(*value, is_i32)
                );
            }
            Some(LoweredTerm::Unterminated) | None => {}
        }

        // 合成中转块紧跟产生它的块打印。
        if let Some(synth) = self.synth_after.get(index).and_then(|synth| synth.as_ref()) {
            out.push('\n');
            let _ = writeln!(out, "{}:", synth.label);
            let _ = writeln!(out, "  br label %{}", self.label_of(synth.target));
        }
    }

    // -- 指令 -------------------------------------------------------------

    fn write_instruction(
        &self,
        out: &mut String,
        block_index: usize,
        inst_index: usize,
        inst: &Instruction,
    ) {
        let result = self
            .results
            .get(block_index)
            .and_then(|row| row.get(inst_index))
            .copied()
            .flatten();
        let prefix = result
            .map(|value| format!("%{} = ", value.raw()))
            .unwrap_or_default();
        let llvm_type = |ty: TypeId| self.module.types.llvm_type(ty);

        match inst {
            Instruction::Alloca(ty) => {
                let align = self.module.align_of(*ty).unwrap_or(1);
                let _ = writeln!(out, "  {prefix}alloca {}, align {align}", llvm_type(*ty));
            }
            Instruction::Load { ptr } => {
                let ty = result
                    .map(|value| self.value_type(value))
                    .unwrap_or(TypeId::I32);
                let align = self.module.align_of(ty).unwrap_or(1);
                let _ = writeln!(
                    out,
                    "  {prefix}load {}, ptr {}, align {align}",
                    llvm_type(ty),
                    self.value_text(*ptr)
                );
            }
            Instruction::Store { value, ptr } => {
                let ty = self.value_type(*value);
                let align = self.module.align_of(ty).unwrap_or(1);
                let _ = writeln!(
                    out,
                    "  store {} {}, ptr {}, align {align}",
                    llvm_type(ty),
                    self.scalar_text(*value, self.is_i32(ty)),
                    self.value_text(*ptr)
                );
            }
            Instruction::GetElementPtr { base, indices } => {
                // opaque pointer：GEP 显式写出 source element type。
                let pointee = self
                    .module
                    .types
                    .pointee(self.value_type(*base))
                    .unwrap_or(TypeId::I32);
                let mut line = format!(
                    "  {prefix}getelementptr inbounds {}, ptr {}",
                    llvm_type(pointee),
                    self.value_text(*base)
                );
                for index in indices {
                    line.push_str(&format!(", i32 {}", self.scalar_text(*index, true)));
                }
                let _ = writeln!(out, "{line}");
            }
            Instruction::Binary { op, lhs, rhs } => {
                let ty = self.value_type(*lhs);
                let is_float = self.module.types.is_f32(ty);
                let _ = writeln!(
                    out,
                    "  {prefix}{} {} {}, {}",
                    op.llvm_text(is_float),
                    llvm_type(ty),
                    self.scalar_text(*lhs, !is_float),
                    self.scalar_text(*rhs, !is_float)
                );
            }
            Instruction::Compare { pred, lhs, rhs } => {
                // 内部结果是 i32；LLVM 的 icmp/fcmp 结果是 i1。
                let ty = self.value_type(*lhs);
                let is_float = self.module.types.is_f32(ty);
                let (mnemonic, pred) = if is_float {
                    ("fcmp", pred.llvm_float_text())
                } else {
                    ("icmp", pred.llvm_int_text())
                };
                let _ = writeln!(
                    out,
                    "  {prefix}{mnemonic} {pred} {} {}, {}",
                    llvm_type(ty),
                    self.scalar_text(*lhs, !is_float),
                    self.scalar_text(*rhs, !is_float)
                );
                // 作为普通 i32 使用时，紧跟着插入 zext，供后续 i32 位置引用 `%zN`。
                if let Some(value) = result {
                    if self.zext_needed.contains(&value) {
                        let _ =
                            writeln!(out, "  %z{} = zext i1 %{} to i32", value.raw(), value.raw());
                    }
                }
            }
            Instruction::IntToFloat(value) => {
                let _ = writeln!(
                    out,
                    "  {prefix}sitofp i32 {} to float",
                    self.scalar_text(*value, true)
                );
            }
            Instruction::FloatToInt(value) => {
                let _ = writeln!(
                    out,
                    "  {prefix}fptosi float {} to i32",
                    self.scalar_text(*value, false)
                );
            }
            Instruction::Call { callee, args } => {
                let signature = self
                    .module
                    .types
                    .function_signature(self.value_type(*callee));
                let (param_types, ret) = match signature {
                    Some((params, ret)) => (params, ret),
                    None => (Vec::new(), TypeId::VOID),
                };
                let arguments = args
                    .iter()
                    .enumerate()
                    .map(|(index, arg)| {
                        let ty = param_types
                            .get(index)
                            .copied()
                            .unwrap_or_else(|| self.value_type(*arg));
                        format!(
                            "{} {}",
                            llvm_type(ty),
                            self.scalar_text(*arg, self.is_i32(ty))
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                // 直接调用函数时打印 `@name`（callee 是 ValueKind::Function）。
                let _ = writeln!(
                    out,
                    "  {prefix}call {} {}({arguments})",
                    llvm_type(ret),
                    self.value_text(*callee)
                );
            }
        }
    }
}

/// 目标块有块参数时才需要为重复边拆分 phi incoming。
fn needs_split(function: &Function, target: BlockId) -> bool {
    function
        .blocks
        .get(target.index())
        .map(|block| !block.params.is_empty())
        .unwrap_or(false)
}

/// 使用分析结果。
struct Uses {
    /// 所有 Compare 指令的结果值（内部类型 i32，LLVM 类型 i1）。
    compare_values: HashSet<ValueId>,
    /// 出现在普通 i32 位置、需要 `zext` 的 Compare 结果。
    zext_needed: HashSet<ValueId>,
    /// 普通 i32 值被用作 Branch cond 的次数。
    nz_uses: HashMap<ValueId, usize>,
}

/// 扫描函数体，找出 Compare 结果以及它们的 i32 使用场景。
fn analyze_uses(module: &Module, function: &Function) -> Uses {
    let mut compare_values = HashSet::new();
    for (index, data) in function.values.iter().enumerate() {
        let ValueKind::Instruction(id) = &data.kind else {
            continue;
        };
        let Some(block) = function.blocks.get(id.block.index()) else {
            continue;
        };
        if matches!(
            block.instructions.get(id.index as usize),
            Some(Instruction::Compare { .. })
        ) {
            compare_values.insert(ValueId::new(index as u32));
        }
    }

    let mut i32_uses = HashSet::new();
    let mut nz_uses: HashMap<ValueId, usize> = HashMap::new();
    let is_i32 = |value: ValueId| {
        function
            .values
            .get(value.index())
            .map(|data| module.types.is_i32(data.ty))
            .unwrap_or(false)
    };
    let mut mark = |value: ValueId| {
        if is_i32(value) {
            i32_uses.insert(value);
        }
    };

    for block in &function.blocks {
        for inst in &block.instructions {
            match inst {
                // 这些位置的操作数不是 i32 标量值（或完全没有 i32 操作数）。
                Instruction::Alloca(_) | Instruction::Load { .. } | Instruction::FloatToInt(_) => {}
                Instruction::Store { value, .. } => mark(*value),
                Instruction::GetElementPtr { indices, .. } => {
                    for index in indices {
                        mark(*index);
                    }
                }
                Instruction::Binary { lhs, rhs, .. } | Instruction::Compare { lhs, rhs, .. } => {
                    mark(*lhs);
                    mark(*rhs);
                }
                Instruction::IntToFloat(value) => mark(*value),
                Instruction::Call { args, .. } => {
                    for arg in args {
                        mark(*arg);
                    }
                }
            }
        }
        match &block.terminator {
            Some(Terminator::Jump { args, .. }) => {
                for arg in args {
                    mark(*arg);
                }
            }
            Some(Terminator::Branch {
                cond,
                then_args,
                else_args,
                ..
            }) => {
                // Compare 结果作为 cond 时直接用 i1；普通 i32 值需要 `icmp ne`。
                if !compare_values.contains(cond) {
                    *nz_uses.entry(*cond).or_insert(0) += 1;
                }
                for arg in then_args.iter().chain(else_args.iter()) {
                    mark(*arg);
                }
            }
            Some(Terminator::Return(Some(value))) => mark(*value),
            Some(Terminator::Return(None)) | None => {}
        }
    }

    let zext_needed = compare_values
        .intersection(&i32_uses)
        .copied()
        .collect::<HashSet<_>>();
    Uses {
        compare_values,
        zext_needed,
        nz_uses,
    }
}

#[cfg(test)]
mod tests {
    use super::float_text;

    #[test]
    fn float_text_always_contains_a_decimal_point() {
        assert_eq!(float_text(0.0), "0.0");
        assert_eq!(float_text(-0.0), "-0.0");
        assert_eq!(float_text(1.0), "1.0");
        assert_eq!(float_text(-1.0), "-1.0");
        assert_eq!(float_text(1.5), "1.5");
        assert_eq!(float_text(2.5), "2.5");
        assert_eq!(float_text(0.1), "0.1");
        assert_eq!(float_text(100.0), "100.0");
        assert_eq!(float_text(0.0001), "0.0001");
        assert_eq!(float_text(16777215.0), "16777215.0");
    }

    #[test]
    fn float_text_uses_scientific_notation_for_extreme_magnitudes() {
        assert_eq!(float_text(1e20), "1.0e20");
        assert_eq!(float_text(1e16), "1.0e16");
        assert_eq!(float_text(1e15), "1000000000000000.0");
        assert_eq!(float_text(1e-5), "1.0e-5");
        assert_eq!(float_text(3.4028235e38), "3.4028235e38");
    }

    #[test]
    fn float_text_prints_non_finite_values_as_double_bit_patterns() {
        assert_eq!(float_text(f32::INFINITY), "0x7FF0000000000000");
        assert_eq!(float_text(f32::NEG_INFINITY), "0xFFF0000000000000");
        assert_eq!(float_text(f32::NAN), "0x7FF8000000000000");
    }
}
