//! The `quickjs` engine's runtime, changed so that one source always makes
//! one component.
//!
//! componentize-qjs runs the plugin's top level under Wizer and saves the
//! runtime's memory into the component. While it starts, the runtime reads
//! three host values: `wasi:random/insecure-seed` for the keys of Rust's hash
//! maps, the wall clock to seed `Math.random`, and the monotonic clock. Wizer
//! passes it the real ones. Each build saved a different heap, with other
//! hash keys, other map orders and other addresses.
//!
//! [`deterministic`] replaces those three imports with functions in the
//! module that return fixed values. The monotonic clock advances 1 ms on
//! each read. The component never calls them after the snapshot, because
//! `--backend-qjs-stub-wasi` turns every WASI import into a trap and the
//! prelude reseeds `Math.random` on activate.
//!
//! The runtime is the one componentize-qjs embeds for `sync` builds, read out
//! of its native binding, so the engine is the one jco would otherwise use.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use wasm_encoder::reencode::{Error as ReencodeError, Reencode, RoundtripReencoder, utils};
use wasm_encoder::{
    CodeSection, ConstExpr, FunctionSection, GlobalSection, GlobalType, ImportSection, Instruction,
    MemArg, Module, SectionId, ValType,
};
use wasmparser::{Parser, Payload, TypeRef};

/// What the replaced imports return.
const SEED: (i64, i64) = (0x5245_4b49_4e44_4c45, 0x7265_6b69_6e64_6c65);
/// 2023-11-14T22:13:20Z.
const WALL_SECONDS: i64 = 1_700_000_000;
const MONOTONIC_STEP_NS: i64 = 1_000_000;

/// The import each replacement stands in for, by its name without the
/// interface version.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Host {
    /// `insecure-seed: func() -> tuple<u64, u64>`, core `(retptr: i32)`.
    InsecureSeed,
    /// `monotonic-clock.now: func() -> u64`, core `() -> i64`.
    MonotonicNow,
    /// `wall-clock.now: func() -> datetime`, core `(retptr: i32)`.
    WallNow,
}

impl Host {
    fn of(module: &str, name: &str) -> Option<Self> {
        let iface = module.split('@').next().unwrap_or(module);
        match (iface, name) {
            ("wasi:random/insecure-seed", "insecure-seed") => Some(Self::InsecureSeed),
            ("wasi:clocks/monotonic-clock", "now") => Some(Self::MonotonicNow),
            ("wasi:clocks/wall-clock", "now") => Some(Self::WallNow),
            _ => None,
        }
    }

    /// The core signature the import must have.
    fn signature(
        self,
    ) -> (
        &'static [wasmparser::ValType],
        &'static [wasmparser::ValType],
    ) {
        use wasmparser::ValType::{I32, I64};
        match self {
            Self::InsecureSeed | Self::WallNow => (&[I32], &[]),
            Self::MonotonicNow => (&[], &[I64]),
        }
    }

    fn body(self, clock_global: u32) -> wasm_encoder::Function {
        let mut f = wasm_encoder::Function::new([]);
        let at = |offset, align| MemArg {
            offset,
            align,
            memory_index: 0,
        };
        match self {
            Self::InsecureSeed => {
                f.instruction(&Instruction::LocalGet(0));
                f.instruction(&Instruction::I64Const(SEED.0));
                f.instruction(&Instruction::I64Store(at(0, 3)));
                f.instruction(&Instruction::LocalGet(0));
                f.instruction(&Instruction::I64Const(SEED.1));
                f.instruction(&Instruction::I64Store(at(8, 3)));
            }
            Self::WallNow => {
                f.instruction(&Instruction::LocalGet(0));
                f.instruction(&Instruction::I64Const(WALL_SECONDS));
                f.instruction(&Instruction::I64Store(at(0, 3)));
                f.instruction(&Instruction::LocalGet(0));
                f.instruction(&Instruction::I32Const(0));
                f.instruction(&Instruction::I32Store(at(8, 2)));
            }
            Self::MonotonicNow => {
                f.instruction(&Instruction::GlobalGet(clock_global));
                f.instruction(&Instruction::I64Const(MONOTONIC_STEP_NS));
                f.instruction(&Instruction::I64Add);
                f.instruction(&Instruction::GlobalSet(clock_global));
                f.instruction(&Instruction::GlobalGet(clock_global));
            }
        }
        f.instruction(&Instruction::End);
        f
    }
}

/// componentize-qjs's native binding for this platform, found from jco's
/// package directory the way Node resolves `import("componentize-qjs")`.
pub(super) fn binding(jco_package: &Path) -> Option<(PathBuf, PathBuf)> {
    let qjs = super::guest::find_up(jco_package, &["node_modules/componentize-qjs/package.json"])?
        .parent()?
        .to_path_buf();
    let node_files = |dir: &Path| -> Vec<PathBuf> {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "node"))
            .collect()
    };
    // napi-rs's loader tries a binary beside its index.js before the
    // platform package.
    if let Some(local) = node_files(&qjs).into_iter().next() {
        return Some((qjs.join("index.js"), local));
    }
    let scope = super::guest::find_up(&qjs, &["node_modules/@andreiltd"])?;
    let mut found: Vec<PathBuf> = std::fs::read_dir(scope)
        .ok()?
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_str()
                .is_some_and(|n| n.starts_with("componentize-qjs-binding-"))
        })
        .flat_map(|e| node_files(&e.path()))
        .collect();
    found.sort();
    let node = found.into_iter().next()?;
    Some((qjs.join("index.js"), node))
}

/// The core modules embedded in `bin` that are componentize-qjs runtimes:
/// `dylink.0` libraries with its `componentize-qjs:init-only` section.
fn embedded_runtimes(bin: &[u8]) -> Vec<&[u8]> {
    const MAGIC: &[u8] = b"\0asm\x01\0\0\0";
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(i) = find(&bin[at..], MAGIC).map(|i| at + i) {
        at = i + MAGIC.len();
        if let Some(len) = module_len(&bin[i..])
            && custom_names(&bin[i..i + len]).any(|n| n == "componentize-qjs:init-only")
        {
            out.push(&bin[i..i + len]);
            at = i + len;
        }
    }
    out
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn leb(b: &[u8], mut i: usize) -> Option<(u64, usize)> {
    let (mut v, mut shift) = (0u64, 0);
    loop {
        let byte = *b.get(i)?;
        i += 1;
        v |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some((v, i));
        }
        shift += 7;
        if shift > 35 {
            return None;
        }
    }
}

/// The length of the core module at the start of `b`, which is followed by
/// unrelated bytes: its sections, in order, up to the first byte that can't
/// start another one. `None` unless it begins with a `dylink.0` section.
fn module_len(b: &[u8]) -> Option<usize> {
    // Section ids in the order a module has them (data count between
    // element and code).
    const ORDER: [u8; 13] = [1, 2, 3, 4, 5, 13, 6, 7, 8, 9, 12, 10, 11];
    let mut i = 8;
    let mut rank = 0;
    let mut first = true;
    while i < b.len() {
        let id = b[i];
        let Some((size, body)) = leb(b, i + 1) else {
            break;
        };
        let end = body.checked_add(usize::try_from(size).ok()?)?;
        if end > b.len() {
            break;
        }
        if id == 0 {
            let (n, name) = leb(b, body)?;
            let name_end = name.checked_add(usize::try_from(n).ok()?)?;
            let ok = name_end <= end
                && n > 0
                && b[name..name_end]
                    .iter()
                    .all(|c| c.is_ascii_graphic() || *c == b' ');
            if !ok || (first && &b[name..name_end] != b"dylink.0") {
                break;
            }
        } else {
            let Some(r) = ORDER.iter().position(|o| *o == id) else {
                break;
            };
            if r < rank {
                break;
            }
            rank = r + 1;
        }
        if first && id != 0 {
            return None;
        }
        first = false;
        i = end;
    }
    (!first).then_some(i)
}

fn custom_names(module: &[u8]) -> impl Iterator<Item = &str> {
    Parser::new(0).parse_all(module).filter_map(|p| match p {
        Ok(Payload::CustomSection(c)) => Some(c.name()),
        _ => None,
    })
}

/// Whether a runtime uses the component-model async ABI (`waitable-set`
/// and the like); the `sync` runtimes don't.
fn is_async(module: &[u8]) -> bool {
    Parser::new(0).parse_all(module).any(|p| match p {
        Ok(Payload::ImportSection(s)) => s
            .into_imports()
            .flatten()
            .any(|i| i.module == "$root" && i.name.contains("waitable")),
        _ => false,
    })
}

/// The runtime componentize-qjs uses for `sync: true`, with the host values
/// it reads at startup fixed.
pub(super) fn deterministic(node_binding: &Path) -> Result<Vec<u8>> {
    let bin = std::fs::read(node_binding)
        .with_context(|| format!("reading {}", node_binding.display()))?;
    let runtimes = embedded_runtimes(&bin);
    // Two sync runtimes: the default and the opt-size one, which is smaller.
    let sync = runtimes
        .into_iter()
        .filter(|m| !is_async(m))
        .max_by_key(|m| m.len())
        .with_context(|| format!("found no QuickJS runtime in {}", node_binding.display()))?;
    patch(sync)
}

/// Index spaces and the imports to replace, from a first pass.
struct Plan {
    /// Function index of each replaced import, with what replaces it.
    replaced: Vec<(u32, Host, u32)>,
    imported_funcs: u32,
    defined_funcs: u32,
    imported_globals: u32,
    defined_globals: u32,
}

fn plan(module: &[u8]) -> Result<Plan> {
    let mut types: Vec<(Vec<wasmparser::ValType>, Vec<wasmparser::ValType>)> = Vec::new();
    let mut plan = Plan {
        replaced: Vec::new(),
        imported_funcs: 0,
        defined_funcs: 0,
        imported_globals: 0,
        defined_globals: 0,
    };
    for payload in Parser::new(0).parse_all(module) {
        match payload? {
            Payload::TypeSection(s) => {
                for ty in s.into_iter_err_on_gc_types() {
                    let f = ty?;
                    types.push((f.params().to_vec(), f.results().to_vec()));
                }
            }
            Payload::ImportSection(s) => {
                for import in s.into_imports() {
                    let import = import?;
                    match import.ty {
                        TypeRef::Func(ty) | TypeRef::FuncExact(ty) => {
                            if let Some(host) = Host::of(import.module, import.name) {
                                let (params, results) = host.signature();
                                let actual = types
                                    .get(ty as usize)
                                    .context("an import names a missing type")?;
                                if actual.0 != params || actual.1 != results {
                                    bail!(
                                        "{}#{} has an unexpected signature",
                                        import.module,
                                        import.name
                                    );
                                }
                                plan.replaced.push((plan.imported_funcs, host, ty));
                            }
                            plan.imported_funcs += 1;
                        }
                        TypeRef::Global(_) => plan.imported_globals += 1,
                        _ => {}
                    }
                }
            }
            Payload::FunctionSection(s) => plan.defined_funcs = s.count(),
            Payload::GlobalSection(s) => plan.defined_globals = s.count(),
            _ => {}
        }
    }
    let mut hosts: Vec<Host> = plan.replaced.iter().map(|r| r.1).collect();
    hosts.sort_by_key(|h| *h as u8);
    hosts.dedup();
    if hosts.len() != 3 || plan.replaced.len() != 3 {
        bail!("the QuickJS runtime doesn't import the clocks and seed this build replaces");
    }
    Ok(plan)
}

/// `module` with the [`Host`] imports replaced by functions appended after
/// its own, and a global for the monotonic clock appended after its own.
fn patch(module: &[u8]) -> Result<Vec<u8>> {
    let plan = plan(module)?;
    let kept_funcs = plan.imported_funcs - 3 + plan.defined_funcs;
    let new_index: HashMap<u32, u32> = plan
        .replaced
        .iter()
        .enumerate()
        .map(|(k, r)| (r.0, kept_funcs + k as u32))
        .collect();
    let mut p = Patcher {
        removed: plan.replaced.iter().map(|r| r.0).collect(),
        new_index,
        plan: &plan,
        clock_global: plan.imported_globals + plan.defined_globals,
        global_done: false,
    };
    let mut out = Module::new();
    p.parse_core_module(&mut out, Parser::new(0), module)
        .map_err(|e| anyhow::anyhow!("rewriting the QuickJS runtime: {e:?}"))?;
    if !p.global_done {
        bail!("the QuickJS runtime has no section the clock's global could follow");
    }
    Ok(out.finish())
}

struct Patcher<'a> {
    /// Function indices of the replaced imports, ascending.
    removed: Vec<u32>,
    new_index: HashMap<u32, u32>,
    plan: &'a Plan,
    clock_global: u32,
    global_done: bool,
}

/// Append the monotonic clock's global, which starts at 0.
fn clock_global(globals: &mut GlobalSection) {
    globals.global(
        GlobalType {
            val_type: ValType::I64,
            mutable: true,
            shared: false,
        },
        &ConstExpr::i64_const(0),
    );
}

/// Whether section `id` comes after the global section, so the clock's
/// global has to be written before it.
fn after_globals(id: SectionId) -> bool {
    matches!(
        id,
        SectionId::Export
            | SectionId::Start
            | SectionId::Element
            | SectionId::DataCount
            | SectionId::Code
            | SectionId::Data
    )
}

impl Reencode for Patcher<'_> {
    type Error = std::convert::Infallible;

    fn function_index(&mut self, func: u32) -> Result<u32, ReencodeError> {
        if let Some(n) = self.new_index.get(&func) {
            return Ok(*n);
        }
        let below = self.removed.iter().filter(|r| **r < func).count() as u32;
        Ok(func - below)
    }

    fn parse_imports(
        &mut self,
        section: &mut ImportSection,
        imports: wasmparser::Imports<'_>,
    ) -> Result<(), ReencodeError> {
        let mut keep = |module: &str, name: &str, ty: TypeRef| -> Result<(), ReencodeError> {
            if matches!(ty, TypeRef::Func(_) | TypeRef::FuncExact(_))
                && Host::of(module, name).is_some()
            {
                return Ok(());
            }
            let ty = RoundtripReencoder.entity_type(ty)?;
            section.import(module, name, ty);
            Ok(())
        };
        match imports {
            wasmparser::Imports::Single(_, i) => keep(i.module, i.name, i.ty)?,
            wasmparser::Imports::Compact1 { module, items } => {
                for item in items {
                    let item = item?;
                    keep(module, item.name, item.ty)?;
                }
            }
            wasmparser::Imports::Compact2 { module, ty, names } => {
                for name in names {
                    keep(module, name?, ty)?;
                }
            }
        }
        Ok(())
    }

    fn parse_function_section(
        &mut self,
        functions: &mut FunctionSection,
        section: wasmparser::FunctionSectionReader<'_>,
    ) -> Result<(), ReencodeError> {
        utils::parse_function_section(self, functions, section)?;
        for (_, _, ty) in &self.plan.replaced {
            functions.function(*ty);
        }
        Ok(())
    }

    fn parse_code_section(
        &mut self,
        code: &mut CodeSection,
        section: wasmparser::CodeSectionReader<'_>,
    ) -> Result<(), ReencodeError> {
        utils::parse_code_section(self, code, section)?;
        for (_, host, _) in &self.plan.replaced {
            code.function(&host.body(self.clock_global));
        }
        Ok(())
    }

    fn parse_global_section(
        &mut self,
        globals: &mut GlobalSection,
        section: wasmparser::GlobalSectionReader<'_>,
    ) -> Result<(), ReencodeError> {
        utils::parse_global_section(self, globals, section)?;
        clock_global(globals);
        self.global_done = true;
        Ok(())
    }

    fn intersperse_section_hook(
        &mut self,
        module: &mut Module,
        _after: Option<SectionId>,
        before: Option<SectionId>,
    ) -> Result<(), ReencodeError> {
        if !self.global_done && before.is_none_or(after_globals) {
            let mut globals = GlobalSection::new();
            clock_global(&mut globals);
            module.section(&globals);
            self.global_done = true;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wasm_encoder::{
        CustomSection, EntityType, ExportKind, ExportSection, Function, MemoryType, TypeSection,
    };

    /// A runtime-shaped module: the three host imports between two others,
    /// and exports that read what they return.
    fn runtime() -> Vec<u8> {
        let mut m = Module::new();
        m.section(&CustomSection {
            name: "dylink.0".into(),
            data: [].as_slice().into(),
        });
        let mut types = TypeSection::new();
        types.ty().function([ValType::I32], []);
        types.ty().function([], [ValType::I64]);
        m.section(&types);
        let mut imports = ImportSection::new();
        let memory = MemoryType {
            minimum: 1,
            maximum: None,
            memory64: false,
            shared: false,
            page_size_log2: None,
        };
        imports.import("env", "memory", memory);
        imports.import("host", "before", EntityType::Function(0));
        imports.import(
            "wasi:random/insecure-seed@0.2.12",
            "insecure-seed",
            EntityType::Function(0),
        );
        imports.import(
            "wasi:clocks/monotonic-clock@0.2.0",
            "now",
            EntityType::Function(1),
        );
        imports.import("host", "after", EntityType::Function(0));
        imports.import(
            "wasi:clocks/wall-clock@0.2.0",
            "now",
            EntityType::Function(0),
        );
        m.section(&imports);
        let mut funcs = FunctionSection::new();
        funcs.function(1).function(1).function(1);
        m.section(&funcs);
        let mut exports = ExportSection::new();
        for (i, name) in ["seed", "mono", "wall"].iter().enumerate() {
            exports.export(name, ExportKind::Func, 5 + i as u32);
        }
        m.section(&exports);
        let mut code = CodeSection::new();
        // Imported functions: 0 `before`, 1 the seed, 2 the monotonic
        // clock, 3 `after`, 4 the wall clock.
        let read = |host: u32| {
            let mut f = Function::new([]);
            f.instruction(&Instruction::I32Const(64));
            f.instruction(&Instruction::Call(host));
            f.instruction(&Instruction::I32Const(0));
            f.instruction(&Instruction::Call(0));
            f.instruction(&Instruction::I32Const(0));
            f.instruction(&Instruction::Call(3));
            f.instruction(&Instruction::I32Const(64));
            f.instruction(&Instruction::I64Load(MemArg {
                offset: 0,
                align: 3,
                memory_index: 0,
            }));
            f.instruction(&Instruction::End);
            f
        };
        code.function(&read(1));
        let mut mono = Function::new([]);
        mono.instruction(&Instruction::Call(2));
        mono.instruction(&Instruction::Drop);
        mono.instruction(&Instruction::Call(2));
        mono.instruction(&Instruction::End);
        code.function(&mono);
        code.function(&read(4));
        m.section(&code);
        m.section(&CustomSection {
            name: "componentize-qjs:init-only".into(),
            data: [].as_slice().into(),
        });
        m.finish()
    }

    #[test]
    fn finds_the_runtime_between_other_bytes() {
        let module = runtime();
        let mut bin = b"\0asm\x01\0\0\0 not a module".to_vec();
        bin.extend_from_slice(&module);
        bin.extend_from_slice(b"\x7f\x00 trailing code");
        assert_eq!(embedded_runtimes(&bin), vec![module.as_slice()]);
    }

    #[test]
    fn the_host_values_are_fixed() {
        let patched = patch(&runtime()).unwrap();
        let imports: Vec<String> = Parser::new(0)
            .parse_all(&patched)
            .filter_map(|p| match p {
                Ok(Payload::ImportSection(s)) => Some(
                    s.into_imports()
                        .map(|i| {
                            let i = i.unwrap();
                            format!("{}#{}", i.module, i.name)
                        })
                        .collect::<Vec<_>>(),
                ),
                _ => None,
            })
            .flatten()
            .collect();
        assert_eq!(imports, ["env#memory", "host#before", "host#after"]);

        let engine = wasmtime::Engine::default();
        let module = wasmtime::Module::new(&engine, &patched).unwrap();
        let mut store = wasmtime::Store::new(&engine, ());
        let memory = wasmtime::Memory::new(&mut store, wasmtime::MemoryType::new(1, None)).unwrap();
        let noop = wasmtime::Func::wrap(&mut store, |_: i32| {});
        let instance = wasmtime::Instance::new(
            &mut store,
            &module,
            &[memory.into(), noop.into(), noop.into()],
        )
        .unwrap();
        let mut call = |name: &str| {
            instance
                .get_typed_func::<(), i64>(&mut store, name)
                .unwrap()
                .call(&mut store, ())
                .unwrap()
        };
        assert_eq!(call("seed"), SEED.0);
        assert_eq!(call("wall"), WALL_SECONDS);
        assert_eq!(call("mono"), 2 * MONOTONIC_STEP_NS);
        assert_eq!(call("mono"), 4 * MONOTONIC_STEP_NS);
    }
}
