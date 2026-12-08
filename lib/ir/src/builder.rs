//! IR Builder：模块级与函数级两层 trait，以及默认实现。
//!
//! 设计见 `docs/ir-architecture.md` 的“Builder / Verifier trait”一节：
//!
//! - [`ModuleBuilder`] 拥有 `Module`，负责类型驻留、全局对象、函数声明/定义；
//! - [`FunctionBuilder`] 操作单个函数，负责基本块、块参数、SSA 值与 terminator；
//! - [`DefaultModuleBuilder`] / [`DefaultFunctionBuilder`] 是默认实现。
//!
//! Builder 在构造时就做即时检查（类型、名字、块参数/跳转实参、terminator 等），
//! 返回结构化 [`IrError`]；它不做全量的 CFG/支配性检查，那属于 verifier。

use crate::error::IrError;
use crate::id::{BlockId, FunctionId, GlobalId, InstructionId, ValueId};
use crate::model::{
    Constant, DataLayout, Function, FunctionType, Global, GlobalInit, Instruction, Module,
    Terminator, ValueData, ValueKind,
};
use crate::ty::{Type, TypeId};

/// 模块级 builder。
pub trait ModuleBuilder {
    type Error;

    /// 目标数据布局。
    fn data_layout(&self) -> DataLayout;

    /// 驻留一个类型。
    fn intern_type(&mut self, ty: Type) -> Result<TypeId, Self::Error>;

    /// 驻留数组类型（元素必须是有尺寸类型）。
    fn array_type(&mut self, element: TypeId, len: usize) -> Result<TypeId, Self::Error>;

    /// 驻留指针类型（pointee 必须是有尺寸类型，V1 不允许 `**T`）。
    fn pointer_type(&mut self, pointee: TypeId) -> Result<TypeId, Self::Error>;

    /// 驻留函数类型。
    fn function_type(&mut self, params: Vec<TypeId>, ret: TypeId) -> Result<TypeId, Self::Error>;

    /// 添加全局对象，返回它的 ID。
    fn add_global(&mut self, global: Global) -> Result<GlobalId, Self::Error>;

    /// 添加函数定义（`is_declaration = false`），返回它的 ID。
    fn add_function(
        &mut self,
        name: String,
        signature: FunctionType,
    ) -> Result<FunctionId, Self::Error>;

    /// 添加函数声明（`is_declaration = true`），返回它的 ID。
    fn add_declaration(
        &mut self,
        name: String,
        signature: FunctionType,
    ) -> Result<FunctionId, Self::Error>;

    /// 取得单个函数的可变借用。
    fn function_mut(&mut self, function: FunctionId) -> Result<&mut Function, Self::Error>;

    /// 只读访问模块。
    fn module(&self) -> &Module;

    /// 可写访问模块（用于创建 [`DefaultFunctionBuilder`]）。
    fn module_mut(&mut self) -> &mut Module;
}

/// 函数级 builder。
pub trait FunctionBuilder {
    type Error;

    /// 新建基本块。`params` 是该块的参数类型（V1 只允许 `i32`/`f32`）。
    fn new_block(
        &mut self,
        name: Option<String>,
        params: Vec<TypeId>,
    ) -> Result<BlockId, Self::Error>;

    /// 给已有基本块追加一个块参数。
    fn add_block_param(&mut self, block: BlockId, ty: TypeId) -> Result<ValueId, Self::Error>;

    /// 创建常量 SSA 值。
    fn constant(&mut self, value: Constant) -> Result<ValueId, Self::Error>;

    /// 创建“全局对象地址”SSA 值。
    fn global_value(&mut self, global: GlobalId) -> Result<ValueId, Self::Error>;

    /// 创建“被调用函数”SSA 值。
    fn function_value(&mut self, function: FunctionId) -> Result<ValueId, Self::Error>;

    /// 校验并返回一个已存在的 SSA 值。
    fn value(&self, value: ValueId) -> Result<ValueId, Self::Error>;

    /// 追加指令；有结果值时返回它的 `ValueId`。
    fn push_inst(
        &mut self,
        block: BlockId,
        inst: Instruction,
    ) -> Result<Option<ValueId>, Self::Error>;

    /// 设置 terminator（一个块只能设置一次）。
    fn set_terminator(&mut self, block: BlockId, term: Terminator) -> Result<(), Self::Error>;
}

/// 默认模块 builder。
#[derive(Clone, Debug)]
pub struct DefaultModuleBuilder {
    module: Module,
}

impl DefaultModuleBuilder {
    /// 用给定数据布局创建空模块。
    pub fn new(data_layout: DataLayout) -> Result<Self, IrError> {
        data_layout.validate()?;
        Ok(Self {
            module: Module::new(data_layout),
        })
    }

    /// 创建 RV64/LP64D 空模块。
    pub fn rv64() -> Result<Self, IrError> {
        Self::new(DataLayout::rv64())
    }

    /// 消费 builder，取得构造好的模块。
    pub fn into_module(self) -> Module {
        self.module
    }

    /// 可写访问模块。
    pub fn module_mut(&mut self) -> &mut Module {
        &mut self.module
    }

    /// 为某个函数创建函数级 builder。
    pub fn function_builder(
        &mut self,
        function: FunctionId,
    ) -> Result<DefaultFunctionBuilder<'_>, IrError> {
        DefaultFunctionBuilder::new(self.module_mut(), function)
    }

    fn check_name(&self, name: &str) -> Result<(), IrError> {
        if name.is_empty() {
            return Err(IrError::DuplicateName {
                name: name.to_string(),
            });
        }
        let duplicate = self.module.globals.iter().any(|global| global.name == name)
            || self
                .module
                .functions
                .iter()
                .any(|function| function.name == name);
        if duplicate {
            return Err(IrError::DuplicateName {
                name: name.to_string(),
            });
        }
        Ok(())
    }

    fn is_valid_param_type(&self, ty: TypeId) -> bool {
        if self.module.is_scalar(ty) {
            return true;
        }
        let Some(pointee) = self.module.types.pointee(ty) else {
            return false;
        };
        self.module.types.is_sized(pointee)
    }

    fn check_signature(&self, signature: &FunctionType) -> Result<(), IrError> {
        let ret = signature.ret;
        if !(self.module.types.is_void(ret)
            || self.module.types.is_i32(ret)
            || self.module.types.is_f32(ret))
        {
            return Err(IrError::InvalidSignature {
                message: format!("invalid return type {ret}"),
            });
        }
        for (index, param) in signature.params.iter().enumerate() {
            if !self.is_valid_param_type(*param) {
                return Err(IrError::InvalidSignature {
                    message: format!("invalid type {param} for parameter {index}"),
                });
            }
        }
        Ok(())
    }

    fn add_callable(
        &mut self,
        name: String,
        signature: FunctionType,
        is_declaration: bool,
    ) -> Result<FunctionId, IrError> {
        self.check_name(&name)?;
        self.check_signature(&signature)?;

        let mut params = Vec::with_capacity(signature.params.len());
        let mut values = Vec::with_capacity(signature.params.len());
        for (index, ty) in signature.params.iter().enumerate() {
            let value = ValueId::new(values.len() as u32);
            values.push(ValueData {
                ty: *ty,
                kind: ValueKind::FunctionParam(index as u32),
            });
            params.push(value);
        }

        let id = FunctionId::new(self.module.functions.len() as u32);
        self.module.functions.push(Function {
            name,
            signature,
            params,
            is_declaration,
            blocks: Vec::new(),
            values,
        });
        Ok(id)
    }
}

impl ModuleBuilder for DefaultModuleBuilder {
    type Error = IrError;

    fn data_layout(&self) -> DataLayout {
        self.module.data_layout
    }

    fn intern_type(&mut self, ty: Type) -> Result<TypeId, IrError> {
        Ok(self.module.types.intern(ty))
    }

    fn array_type(&mut self, element: TypeId, len: usize) -> Result<TypeId, IrError> {
        if !self.module.types.is_sized(element) {
            return Err(IrError::InvalidType {
                type_id: element,
                message: "array element must be a sized object type".to_string(),
            });
        }
        Ok(self.module.types.array_type(element, len))
    }

    fn pointer_type(&mut self, pointee: TypeId) -> Result<TypeId, IrError> {
        if !self.module.types.is_sized(pointee) {
            return Err(IrError::InvalidType {
                type_id: pointee,
                message: "pointer pointee must be a sized object type".to_string(),
            });
        }
        Ok(self.module.types.pointer_type(pointee))
    }

    fn function_type(&mut self, params: Vec<TypeId>, ret: TypeId) -> Result<TypeId, IrError> {
        self.check_signature(&FunctionType::new(params.clone(), ret))?;
        Ok(self.module.types.function_type(params, ret))
    }

    fn add_global(&mut self, global: Global) -> Result<GlobalId, IrError> {
        self.check_name(&global.name)?;
        if !self.module.types.is_sized(global.ty) {
            return Err(IrError::InvalidGlobalDef {
                message: format!("type {} is not a sized object type", global.ty),
            });
        }
        let size = self
            .module
            .size_of(global.ty)
            .ok_or(IrError::InvalidGlobalDef {
                message: format!("type {} has no layout", global.ty),
            })?;
        if size == 0 {
            return Err(IrError::InvalidGlobalDef {
                message: "zero-sized globals are not allowed in V1".to_string(),
            });
        }
        if let GlobalInit::Leaves(leaves) = &global.init {
            let expected = self.module.types.leaf_count(global.ty);
            if leaves.len() != expected {
                return Err(IrError::InvalidGlobalDef {
                    message: format!(
                        "initializer has {} leaves, expected {expected}",
                        leaves.len()
                    ),
                });
            }
            let leaf_ty = self.module.types.leaf_type(global.ty);
            for (index, leaf) in leaves.iter().enumerate() {
                if leaf.ty() != leaf_ty {
                    return Err(IrError::InvalidGlobalDef {
                        message: format!(
                            "initializer leaf {index} has type {}, expected {leaf_ty}",
                            leaf.ty()
                        ),
                    });
                }
            }
        }
        let id = GlobalId::new(self.module.globals.len() as u32);
        self.module.globals.push(global);
        Ok(id)
    }

    fn add_function(
        &mut self,
        name: String,
        signature: FunctionType,
    ) -> Result<FunctionId, IrError> {
        self.add_callable(name, signature, false)
    }

    fn add_declaration(
        &mut self,
        name: String,
        signature: FunctionType,
    ) -> Result<FunctionId, IrError> {
        self.add_callable(name, signature, true)
    }

    fn function_mut(&mut self, function: FunctionId) -> Result<&mut Function, IrError> {
        self.module
            .functions
            .get_mut(function.index())
            .ok_or_else(|| IrError::InvalidFunction {
                function,
                message: "unknown function id".to_string(),
            })
    }

    fn module(&self) -> &Module {
        &self.module
    }

    fn module_mut(&mut self) -> &mut Module {
        &mut self.module
    }
}

/// 默认函数 builder。
#[derive(Debug)]
pub struct DefaultFunctionBuilder<'a> {
    module: &'a mut Module,
    function: FunctionId,
}

impl<'a> DefaultFunctionBuilder<'a> {
    /// 为 `module.functions[function]` 创建 builder。
    pub fn new(module: &'a mut Module, function: FunctionId) -> Result<Self, IrError> {
        if module.function(function).is_none() {
            return Err(IrError::InvalidFunction {
                function,
                message: "unknown function id".to_string(),
            });
        }
        Ok(Self { module, function })
    }

    fn function_ref(&self) -> Result<&Function, IrError> {
        self.module
            .function(self.function)
            .ok_or_else(|| IrError::InvalidFunction {
                function: self.function,
                message: "unknown function id".to_string(),
            })
    }

    fn function_mut_inner(&mut self) -> Result<&mut Function, IrError> {
        self.module
            .functions
            .get_mut(self.function.index())
            .ok_or_else(|| IrError::InvalidFunction {
                function: self.function,
                message: "unknown function id".to_string(),
            })
    }

    fn check_block_mut(&mut self, block: BlockId) -> Result<&mut Function, IrError> {
        let function_id = self.function;
        let function = self.function_mut_inner()?;
        if block.index() >= function.blocks.len() {
            return Err(IrError::UnknownBlock {
                function: function_id,
                block,
            });
        }
        Ok(function)
    }

    fn intern_value(&mut self, ty: TypeId, kind: ValueKind) -> ValueId {
        let function = &mut self.module.functions[self.function.index()];
        let id = ValueId::new(function.values.len() as u32);
        function.values.push(ValueData { ty, kind });
        id
    }
}

impl FunctionBuilder for DefaultFunctionBuilder<'_> {
    type Error = IrError;

    fn new_block(&mut self, name: Option<String>, params: Vec<TypeId>) -> Result<BlockId, IrError> {
        // 只读检查阶段：块名、参数类型。
        let (block_id, block_name) = {
            let function = self.function_ref()?;
            if function.is_declaration {
                return Err(IrError::InvalidBlockDef {
                    message: format!("function {} is a declaration", self.function),
                });
            }
            let block_id = BlockId::new(function.blocks.len() as u32);
            let block_name = name.unwrap_or_else(|| {
                if function.blocks.is_empty() {
                    "entry".to_string()
                } else {
                    format!("bb{}", block_id.raw())
                }
            });
            if function
                .blocks
                .iter()
                .any(|existing| existing.name == block_name)
            {
                return Err(IrError::InvalidBlockDef {
                    message: format!("duplicate block name `{block_name}`"),
                });
            }
            for (position, ty) in params.iter().enumerate() {
                if !self.module.is_scalar(*ty) {
                    return Err(IrError::InvalidBlockParam {
                        function: self.function,
                        block: block_id,
                        parameter: position,
                        type_id: *ty,
                    });
                }
            }
            (block_id, block_name)
        };

        let function = self.function_mut_inner()?;
        // 先记录块参数的值 ID，再统一插入值表与块表。
        let base_value = function.values.len() as u32;
        let value_ids: Vec<ValueId> = params
            .iter()
            .enumerate()
            .map(|(index, _)| ValueId::new(base_value + index as u32))
            .collect();
        for (index, ty) in params.iter().enumerate() {
            function.values.push(ValueData {
                ty: *ty,
                kind: ValueKind::BlockParam {
                    block: block_id,
                    index: index as u32,
                },
            });
        }
        function.blocks.push(crate::model::BasicBlock {
            name: block_name,
            params: value_ids,
            instructions: Vec::new(),
            terminator: None,
        });
        Ok(block_id)
    }

    fn add_block_param(&mut self, block: BlockId, ty: TypeId) -> Result<ValueId, IrError> {
        if !self.module.is_scalar(ty) {
            let parameter = self
                .function_ref()?
                .blocks
                .get(block.index())
                .map(|block| block.params.len())
                .unwrap_or(0);
            return Err(IrError::InvalidBlockParam {
                function: self.function,
                block,
                parameter,
                type_id: ty,
            });
        }
        let function = self.check_block_mut(block)?;
        let block_ref = &mut function.blocks[block.index()];
        if block_ref.terminator.is_some() {
            return Err(IrError::InvalidBlockDef {
                message: "cannot add a block parameter after the terminator".to_string(),
            });
        }
        let index = block_ref.params.len() as u32;
        let value = ValueId::new(function.values.len() as u32);
        function.values.push(ValueData {
            ty,
            kind: ValueKind::BlockParam { block, index },
        });
        function.blocks[block.index()].params.push(value);
        Ok(value)
    }

    fn constant(&mut self, value: Constant) -> Result<ValueId, IrError> {
        let ty = value.ty();
        Ok(self.intern_value(ty, ValueKind::Constant(value)))
    }

    fn global_value(&mut self, global: GlobalId) -> Result<ValueId, IrError> {
        let global_ty =
            self.module
                .global(global)
                .map(|global| global.ty)
                .ok_or(IrError::InvalidValueDef {
                    message: format!("unknown global {global}"),
                })?;
        let pointer_ty = self.module.types.pointer_type(global_ty);
        Ok(self.intern_value(pointer_ty, ValueKind::Global(global)))
    }

    fn function_value(&mut self, function: FunctionId) -> Result<ValueId, IrError> {
        let signature = self
            .module
            .function(function)
            .map(|function| function.signature.clone())
            .ok_or(IrError::InvalidValueDef {
                message: format!("unknown function {function}"),
            })?;
        let function_ty = self
            .module
            .types
            .function_type(signature.params, signature.ret);
        Ok(self.intern_value(function_ty, ValueKind::Function(function)))
    }

    fn value(&self, value: ValueId) -> Result<ValueId, IrError> {
        if value.index() < self.function_ref()?.values.len() {
            Ok(value)
        } else {
            Err(IrError::InvalidValue {
                function: self.function,
                value,
            })
        }
    }

    fn push_inst(&mut self, block: BlockId, inst: Instruction) -> Result<Option<ValueId>, IrError> {
        // alloca 只允许出现在 entry block。
        if matches!(&inst, Instruction::Alloca(_)) && block != BlockId::new(0) {
            return Err(IrError::AllocaNotInEntry {
                function: self.function,
                block,
            });
        }

        // 先用 &self 做指令语义检查并驻留结果类型，再进行修改。
        let result_ty = self
            .module
            .instruction_result_type(self.function, &inst)?
            .map(|ty| self.module.types.intern(ty));

        let function = self.check_block_mut(block)?;
        let block_ref = &function.blocks[block.index()];
        if block_ref.terminator.is_some() {
            return Err(IrError::InvalidBlockDef {
                message: "cannot push an instruction after the terminator".to_string(),
            });
        }
        let instruction_id = InstructionId::new(block, block_ref.instructions.len() as u32);

        let result_value = result_ty.map(|ty| {
            let value = ValueId::new(function.values.len() as u32);
            function.values.push(ValueData {
                ty,
                kind: ValueKind::Instruction(instruction_id),
            });
            value
        });
        function.blocks[block.index()].instructions.push(inst);
        Ok(result_value)
    }

    fn set_terminator(&mut self, block: BlockId, term: Terminator) -> Result<(), IrError> {
        if self
            .function_ref()?
            .blocks
            .get(block.index())
            .map(|block| block.terminator.is_some())
            .unwrap_or(false)
        {
            return Err(IrError::InvalidTerminator {
                function: self.function,
                block,
                message: "block already has a terminator".to_string(),
            });
        }
        self.module.check_terminator(self.function, block, &term)?;
        let function = self.check_block_mut(block)?;
        function.blocks[block.index()].terminator = Some(term);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::DataLayout;

    fn builder() -> DefaultModuleBuilder {
        DefaultModuleBuilder::new(DataLayout::rv64()).unwrap()
    }

    #[test]
    fn module_builder_interns_types_and_functions() {
        let mut builder = builder();
        let i32_ty = builder.intern_type(Type::I32).unwrap();
        let array = builder.array_type(i32_ty, 3).unwrap();
        let ptr = builder.pointer_type(array).unwrap();
        let function_ty = builder.function_type(vec![ptr], i32_ty).unwrap();
        assert_eq!(builder.module().types.size_of(array), Some(12));
        assert!(matches!(
            builder.module().types.get(function_ty),
            Type::Function(..)
        ));
    }

    #[test]
    fn module_builder_rejects_bad_types_and_duplicate_names() {
        let mut builder = builder();
        let ptr = builder.pointer_type(TypeId::I32).unwrap();
        assert!(builder.array_type(ptr, 2).is_err());
        assert!(builder.pointer_type(ptr).is_err());
        assert!(builder.function_type(vec![ptr], TypeId::I32).is_ok());

        builder
            .add_function("f".to_string(), FunctionType::new(vec![], TypeId::I32))
            .unwrap();
        assert!(builder
            .add_declaration("f".to_string(), FunctionType::new(vec![], TypeId::I32))
            .is_err());
    }

    #[test]
    fn function_builder_builds_a_simple_function() {
        let mut module_builder = builder();
        let function = module_builder
            .add_function("main".to_string(), FunctionType::new(vec![], TypeId::I32))
            .unwrap();
        {
            let mut builder = module_builder.function_builder(function).unwrap();
            let entry = builder.new_block(None, vec![]).unwrap();
            let inst = builder
                .push_inst(entry, Instruction::Alloca(TypeId::I32))
                .unwrap()
                .expect("alloca returns a pointer");
            let forty_two = builder.constant(Constant::Int(42)).unwrap();
            builder
                .push_inst(
                    entry,
                    Instruction::Store {
                        value: forty_two,
                        ptr: inst,
                    },
                )
                .unwrap();
            let loaded = builder
                .push_inst(entry, Instruction::Load { ptr: inst })
                .unwrap()
                .unwrap();
            builder
                .set_terminator(entry, Terminator::Return(Some(loaded)))
                .unwrap();
        }

        let module = module_builder.into_module();
        let function = module.function(function).unwrap();
        assert_eq!(function.blocks.len(), 1);
        assert!(function.blocks[0].terminator.is_some());
    }

    #[test]
    fn alloca_is_restricted_to_entry_block() {
        let mut module_builder = builder();
        let function = module_builder
            .add_function("f".to_string(), FunctionType::new(vec![], TypeId::I32))
            .unwrap();
        let mut builder = module_builder.function_builder(function).unwrap();
        builder.new_block(None, vec![]).unwrap();
        let second = builder.new_block(None, vec![]).unwrap();
        assert!(builder
            .push_inst(second, Instruction::Alloca(TypeId::I32))
            .is_err());
    }
}
