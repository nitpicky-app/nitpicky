//! This computer's details, a short speed test and the graphics cards (the estimate in extension/lib/speed.ts reads them).
//!
//! Nothing here leaves the computer: the result is saved beside settings.json (`speed-test.json`) and served to the popup and,
//! over the local gate, to the extension (serve.rs).
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// The speed test's compute graph, built by scripts/make_bench_graph.py: one [128, 768] x [768, 768] MatMul, operands as inputs.
const GRAPH: &[u8] = include_bytes!("../../../engine/assets/bench-matmul.onnx");

/// The same shape as `Machine` in extension/lib/speed.ts.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Machine {
    pub cpu: Option<String>,
    pub cores: Option<u32>,
    pub threads: u32,
    pub base_mhz: Option<u32>,
    pub ram_gb: Option<f64>,
    pub mem_type: Option<String>,
    pub mem_mhz: Option<u32>,
}

/// The same shape as `Bench` in extension/lib/speed.ts: higher is faster.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Bench {
    pub single: f64,
    pub multi: f64,
    pub mem_gbps: f64,
}

/// A graphics card: its name and dedicated video memory, which identify it (the index can change with a driver or a monitor);
/// `dxgi_index` is its place in DXGI's list, which DirectML's device_id uses.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Card {
    pub name: String,
    pub memory_mb: u64,
    pub dxgi_index: u32,
    /// System memory the card can borrow (an integrated card has a small dedicated part and uses this): 0 for a card with its own.
    #[serde(default)]
    pub shared_mb: u64,
    /// The graphics driver's version ("32.0.101.6881"), from DXGI: a saved check is for one driver (gpu_check.rs).
    #[serde(default)]
    pub driver: String,
}

impl Card {
    /// The memory a model can use on this card, in MB: its own, or for an integrated card (less than 1 GB of its own) the system memory it shares.
    pub fn usable_mb(&self) -> u64 {
        if self.memory_mb < 1024 { self.memory_mb + self.shared_mb } else { self.memory_mb }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SpeedResult {
    pub machine: Machine,
    pub bench: Option<Bench>,
    pub cards: Vec<Card>,
    /// Each model's last checks' seconds a sentence on this computer (`Timings`): the estimate's real numbers once there are enough.
    #[serde(default)]
    pub timings: std::collections::BTreeMap<String, Vec<f64>>,
    /// The models that run on a graphics card now, by id, with the seconds their check measured there (a sentence; for a speech model 10 s of speech):
    /// the list shows these, "measured on your graphics card", in place of the estimate (`gpu_figures`).
    #[serde(default)]
    pub gpu: std::collections::BTreeMap<String, f64>,
}

/// The key a check's seconds are kept under: the model's id, with "@gpu" when the grammar models ran on a graphics card (`device`, the engine's card).
pub fn timing_key(model: &str, device: Option<u32>) -> String {
    if device.is_some() { format!("{model}@gpu") } else { model.to_string() }
}

/// The models the saved switches run on a card now, with what their check measured there (the saved pass: `gpu_check::section_state` says in use). A
/// speech model's figure is scaled to 10 s of speech from the check's clips, `clip_seconds` long on average.
pub fn gpu_figures(s: &crate::settings::Settings, cards: &[Card], checks: &crate::gpu_check::GpuChecks, version: &str, clip_seconds: f64) -> std::collections::BTreeMap<String, f64> {
    use crate::gpu_check::{note, section_state, GpuState, GpuVerdict, Section};
    let mut out = std::collections::BTreeMap::new();
    for (section, scale) in [(Section::Grammar, 1.0), (Section::Dictation, 10.0 / clip_seconds.max(0.1))] {
        let model = crate::state::check_model(s, section);
        if let GpuState::InUse { verdict: GpuVerdict::Passed { gpu_s, .. } } = section_state(crate::gpu_check::choice(s, section), section, &model, cards, checks, version, note(section)) {
            out.insert(model, (gpu_s * scale * 1e4).round() / 1e4);
        }
    }
    out
}

/// How many checks' times are kept for each model.
const KEPT: usize = 20;

/// The seconds each model's last checks took, by model id: `timings.json` beside settings.json. Seconds only, never the text.
#[derive(Default)]
pub struct Timings(pub std::collections::BTreeMap<String, Vec<f64>>);

impl Timings {
    pub fn load(dir: &Path) -> Timings {
        Timings(std::fs::read_to_string(dir.join("timings.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default())
    }

    /// Adds one time; the newest `KEPT` stay. A time that isn't a positive number is dropped.
    pub fn add(&mut self, model: &str, seconds: f64) {
        if !(seconds.is_finite() && seconds > 0.0) {
            return;
        }
        let list = self.0.entry(model.to_string()).or_default();
        list.push((seconds * 1e4).round() / 1e4);
        let extra = list.len().saturating_sub(KEPT);
        list.drain(..extra);
    }

    /// A record only: if it can't be written the times start over.
    pub fn save(&self, dir: &Path) {
        let _ = std::fs::create_dir_all(dir).and_then(|_| std::fs::write(dir.join("timings.json"), serde_json::to_string(&self.0).unwrap_or_default()));
    }

    /// Adds a time to the file and saves it.
    // ponytail: read and written whole for each check; a check takes far longer than a small file. Batch the writes if sentences get quick.
    pub fn record(dir: &Path, model: &str, seconds: f64) {
        let mut t = Timings::load(dir);
        t.add(model, seconds);
        t.save(dir);
    }
}

/// An adapter as DXGI lists it, before the software ones are dropped.
pub struct Adapter {
    pub name: String,
    pub memory_mb: u64,
    pub shared_mb: u64,
    pub driver: String,
    pub software: bool,
}

/// The listed cards: hardware adapters only ("Microsoft Basic Render Driver" is software), each with its index in the full list.
pub fn hardware_cards(adapters: Vec<Adapter>) -> Vec<Card> {
    adapters.into_iter().enumerate().filter(|(_, a)| !a.software).map(|(i, a)| Card { name: a.name, memory_mb: a.memory_mb, dxgi_index: i as u32, shared_mb: a.shared_mb, driver: a.driver }).collect()
}

/// The DXGI index (DirectML's device id) of the card `choice` saved, or None: switched off, no card saved, or the card is gone (a different
/// name or memory size). Never another card.
pub fn resolve_card(choice: &crate::settings::GpuChoice, cards: &[Card]) -> Option<u32> {
    let saved = choice.card.as_ref().filter(|_| choice.on)?;
    cards.iter().find(|c| c.name == saved.name && c.memory_mb == saved.memory_mb).map(|c| c.dxgi_index)
}

/// Memory type and speed from an SMBIOS table (what GetSystemFirmwareTable('RSMB') returns): the first populated type 17 device's
/// MemoryType (byte 0x12; 26 DDR4, 34 DDR5, 30 LPDDR4, 35 LPDDR5, anything else "unknown") and Speed (word 0x15).
pub fn memory_from_smbios(table: &[u8]) -> (Option<String>, Option<u32>) {
    // 8 bytes of header (the last 4 are the structures' length), then the structures: type, length, handle, the formatted area,
    // then strings ending in an empty one (two zero bytes).
    let mut at = 8;
    while let (Some(&kind), Some(&len)) = (table.get(at), table.get(at + 1)) {
        let len = len as usize;
        if kind == 127 || len < 4 {
            break;
        }
        let word = |o: usize| table.get(at + o..at + o + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
        if kind == 17 {
            if let (Some(size), Some(&code)) = (word(0x0C), table.get(at + 0x12)) {
                if size != 0 {
                    let name = match code {
                        26 => "DDR4",
                        34 => "DDR5",
                        30 => "LPDDR4",
                        35 => "LPDDR5",
                        _ => "unknown",
                    };
                    return (Some(name.into()), word(0x15).map(u32::from).filter(|&s| s != 0));
                }
            }
        }
        // Past the formatted area, to the double zero that ends the strings.
        let mut end = at + len;
        while end + 1 < table.len() && !(table[end] == 0 && table[end + 1] == 0) {
            end += 1;
        }
        at = end + 2;
    }
    (None, None)
}

#[cfg(windows)]
mod os {
    use super::{Adapter, Machine};
    use windows::core::Interface;
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIDevice, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE};
    use windows::Win32::System::SystemInformation::{GetLogicalProcessorInformationEx, GetSystemFirmwareTable, GlobalMemoryStatusEx, FIRMWARE_TABLE_PROVIDER, MEMORYSTATUSEX, RelationProcessorCore};
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    use windows::Win32::System::Threading::GetSystemTimes;
    use winreg::{enums::HKEY_LOCAL_MACHINE, RegKey};

    /// The share of the processor in use over half a second, 0 to 1 (1 when Windows won't say: not a quiet machine).
    pub fn cpu_load() -> f64 {
        fn times() -> Option<(u64, u64)> {
            let (mut idle, mut kernel, mut user) = Default::default();
            unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
            let n = |t: windows::Win32::Foundation::FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
            Some((n(idle), n(kernel) + n(user))) // kernel time includes the idle time
        }
        let Some((idle, total)) = times() else { return 1.0 };
        std::thread::sleep(std::time::Duration::from_millis(500));
        let Some((idle2, total2)) = times() else { return 1.0 };
        let all = total2.saturating_sub(total).max(1);
        1.0 - (idle2.saturating_sub(idle) as f64 / all as f64).min(1.0)
    }

    /// Whether Windows battery saver is on (SYSTEM_POWER_STATUS.SystemStatusFlag).
    pub fn battery_saver() -> bool {
        let mut status = SYSTEM_POWER_STATUS::default();
        unsafe { GetSystemPowerStatus(&mut status) }.is_ok() && status.SystemStatusFlag == 1
    }

    pub fn read() -> Machine {
        let key = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0").ok();
        let cpu = key.as_ref().and_then(|k| k.get_value::<String, _>("ProcessorNameString").ok()).map(|s| s.trim().to_string());
        let base_mhz = key.as_ref().and_then(|k| k.get_value::<u32, _>("~MHz").ok());
        let (mem_type, mem_mhz) = firmware_memory();
        Machine {
            cpu,
            cores: cores(),
            threads: std::thread::available_parallelism().map_or(1, |n| n.get() as u32),
            base_mhz,
            ram_gb: ram_gb(),
            mem_type,
            mem_mhz,
        }
    }

    /// Physical cores as Windows counts them (P and E cores alike): the processor-core records.
    pub fn cores() -> Option<u32> {
        core_classes().map(|c| c.len() as u32)
    }

    /// Each physical core's efficiency class: higher is faster (all alike on a processor without fast and efficient cores).
    pub fn core_classes() -> Option<Vec<u8>> {
        let mut len = 0u32;
        // The first call only says how big the buffer must be.
        let _ = unsafe { GetLogicalProcessorInformationEx(RelationProcessorCore, None, &mut len) };
        if len == 0 {
            return None;
        }
        let mut buf = vec![0u8; len as usize];
        unsafe { GetLogicalProcessorInformationEx(RelationProcessorCore, Some(buf.as_mut_ptr().cast()), &mut len) }.ok()?;
        // Each record: Relationship (i32), Size (u32), then PROCESSOR_RELATIONSHIP: Flags (u8), EfficiencyClass (u8), the rest.
        let (mut at, mut classes) = (0usize, Vec::new());
        while at + 10 <= len as usize {
            let size = u32::from_le_bytes(buf[at + 4..at + 8].try_into().ok()?) as usize;
            if size == 0 {
                break;
            }
            classes.push(buf[at + 9]);
            at += size;
        }
        (!classes.is_empty()).then_some(classes)
    }

    /// The bytes free on the disk `dir` is (or will be) on.
    pub fn disk_free(dir: &std::path::Path) -> Option<u64> {
        let there = dir.ancestors().find(|d| d.is_dir())?;
        let mut free = 0u64;
        unsafe { windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(&windows::core::HSTRING::from(there), Some(&mut free), None, None) }.ok()?;
        Some(free)
    }

    /// Memory no program is using now, in bytes.
    pub fn memory_free() -> Option<u64> {
        let mut status = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
        Some(status.ullAvailPhys)
    }

    fn ram_gb() -> Option<f64> {
        let mut status = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
        Some((status.ullTotalPhys as f64 / (1u64 << 30) as f64 * 10.0).round() / 10.0)
    }

    fn firmware_memory() -> (Option<String>, Option<u32>) {
        let rsmb = FIRMWARE_TABLE_PROVIDER(u32::from_be_bytes(*b"RSMB"));
        let len = unsafe { GetSystemFirmwareTable(rsmb, 0, None) } as usize;
        if len == 0 {
            return (None, None);
        }
        let mut buf = vec![0u8; len];
        let got = unsafe { GetSystemFirmwareTable(rsmb, 0, Some(&mut buf)) } as usize;
        super::memory_from_smbios(&buf[..got.min(len)])
    }

    pub fn adapters() -> Vec<Adapter> {
        let factory = unsafe { CreateDXGIFactory1::<IDXGIFactory1>() };
        let Ok(factory) = factory else { return vec![] };
        let mut out = Vec::new();
        let mut i = 0;
        while let Ok(adapter) = unsafe { factory.EnumAdapters1(i) } {
            i += 1;
            let Ok(d) = (unsafe { adapter.GetDesc1() }) else {
                // Keep its place in the index even when it can't be read; it is never listed.
                out.push(Adapter { name: String::new(), memory_mb: 0, shared_mb: 0, driver: String::new(), software: true });
                continue;
            };
            let end = d.Description.iter().position(|&c| c == 0).unwrap_or(d.Description.len());
            // The user-mode driver's version, four 16-bit parts (DXGI's CheckInterfaceSupport), as Windows shows it: 32.0.101.6881.
            let driver = unsafe { adapter.CheckInterfaceSupport(&IDXGIDevice::IID) }.map(|v| format!("{}.{}.{}.{}", (v >> 48) & 0xffff, (v >> 32) & 0xffff, (v >> 16) & 0xffff, v & 0xffff)).unwrap_or_default();
            out.push(Adapter {
                name: String::from_utf16_lossy(&d.Description[..end]),
                memory_mb: d.DedicatedVideoMemory as u64 >> 20,
                shared_mb: d.SharedSystemMemory as u64 >> 20,
                driver,
                // 0x1414 is Microsoft: the basic render driver and the remote display adapter.
                software: d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 || d.VendorId == 0x1414,
            });
        }
        out
    }
}

pub use os::{disk_free, memory_free};

#[cfg(not(windows))]
mod os {
    use super::{Adapter, Machine};
    pub fn cpu_load() -> f64 {
        1.0
    }
    pub fn battery_saver() -> bool {
        false
    }
    pub fn disk_free(_dir: &std::path::Path) -> Option<u64> {
        None
    }
    pub fn memory_free() -> Option<u64> {
        None
    }
    pub fn read() -> Machine {
        Machine { cpu: None, cores: None, threads: std::thread::available_parallelism().map_or(1, |n| n.get() as u32), base_mhz: None, ram_gb: None, mem_type: None, mem_mhz: None }
    }
    pub fn core_classes() -> Option<Vec<u8>> {
        None
    }
    pub fn cores() -> Option<u32> {
        None
    }
    pub fn adapters() -> Vec<Adapter> {
        vec![]
    }
}

pub fn read_machine() -> Machine {
    os::read()
}

pub fn cards() -> Vec<Card> {
    hardware_cards(os::adapters())
}

/// llama-server's Vulkan devices, asked for once per binary and graphics driver in a session (`nitpicky_server::vulkan_devices_cached`): the
/// Settings and Tools tabs and each server start ask, and each ask would start llama-server.
pub fn vulkan_list(llama: &Path) -> Vec<(String, String)> {
    let drivers = cards().iter().map(|c| c.driver.clone()).collect::<Vec<_>>().join("|");
    nitpicky_server::vulkan_devices_cached(llama, &drivers)
}

const RUN_FOR: Duration = Duration::from_millis(150);
const COPY_BYTES: usize = 256 << 20;
const COPIES: usize = 4;

/// Matrix multiplies a second through `graph` on `threads` intra-op threads, for 0.15 s.
fn matmuls_per_second(env: &ort::environment::Environment, graph: &[u8], threads: usize) -> Result<f64, String> {
    use ort::session::{builder::GraphOptimizationLevel, Session};
    use ort::value::TensorRef;
    fn err(e: impl std::fmt::Display) -> String {
        format!("onnx runtime: {e}")
    }
    let mut session = Session::builder(env)
        .map_err(err)?
        .with_optimization_level(GraphOptimizationLevel::Level3)
        .map_err(err)?
        .with_intra_threads(threads)
        .map_err(err)?
        .commit_from_memory(graph)
        .map_err(err)?;
    // Not all zeros: some kernels are quicker on them.
    let a: Vec<f32> = (0..128 * 768).map(|i| (i % 17) as f32 * 0.01).collect();
    let b: Vec<f32> = (0..768 * 768).map(|i| (i % 13) as f32 * 0.01).collect();
    let mut run = || -> Result<(), String> {
        let inputs = ort::inputs!["a" => TensorRef::from_array_view(([128usize, 768], &a[..])).map_err(err)?, "b" => TensorRef::from_array_view(([768usize, 768], &b[..])).map_err(err)?];
        session.run(inputs).map(|_| ()).map_err(err)
    };
    run()?; // warm-up: the first run allocates
    let (start, mut n) = (Instant::now(), 0u32);
    while start.elapsed() < RUN_FOR {
        run()?;
        n += 1;
    }
    Ok(n as f64 / start.elapsed().as_secs_f64())
}

/// Copy speed in GB/s: `COPIES` copies of 256 MB.
fn copy_gbps() -> f64 {
    let src = vec![1u8; COPY_BYTES];
    let mut dst = vec![2u8; COPY_BYTES];
    let start = Instant::now();
    for _ in 0..COPIES {
        dst.copy_from_slice(std::hint::black_box(&src));
        std::hint::black_box(&mut dst);
    }
    (COPIES * COPY_BYTES) as f64 / start.elapsed().as_secs_f64() / 1e9
}

/// ONNX Runtime allows one environment per process. This one is the speed test's own, so it must run in a process that has no
/// model loaded: the app runs it in a child (`child`).
fn environment() -> Result<&'static ort::environment::Environment, String> {
    static ENV: OnceLock<Result<ort::environment::Environment, String>> = OnceLock::new();
    ENV.get_or_init(|| ort::init().build().map_err(|e| format!("onnx runtime: {e}"))).as_ref().map_err(Clone::clone)
}

/// The speed test: `single` on one thread, `multi` on `threads`, `memGbps` by copying memory.
pub fn bench(graph: &[u8], threads: usize) -> Result<Bench, String> {
    let env = environment()?;
    Ok(Bench { single: matmuls_per_second(env, graph, 1)?, multi: matmuls_per_second(env, graph, threads.max(1))?, mem_gbps: copy_gbps() })
}

/// The flag the app is started with to run the test alone, in a process of its own (see `bench` for why).
pub const CHILD_FLAG: &str = "--speed-bench";

/// `nitpicky --speed-bench <threads>`: prints the test as one JSON line.
pub fn child(threads: usize) -> i32 {
    match bench(GRAPH, threads) {
        Ok(b) => {
            println!("{}", serde_json::to_string(&b).unwrap_or_default());
            0
        }
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

/// The speed test's thread count: the one the estimates in extension/lib/speed.ts were measured with, whatever the checks use.
const BENCH_THREADS: usize = 4;

/// ONNX Runtime's threads per model for the grammar, on this computer.
pub fn grammar_threads() -> usize {
    static THREADS: OnceLock<usize> = OnceLock::new();
    *THREADS.get_or_init(|| threads_for(os::cores()))
}

/// One a physical core, 4 to 12: on 16 cores (Core Ultra 9 285H) the first check of a 12-sentence text takes 1.36 s at 4, 1.09 at 8
/// and 1.02 at 12, with the same answers. Not known: 4.
fn threads_for(cores: Option<u32>) -> usize {
    cores.unwrap_or(4).clamp(4, 12) as usize
}

/// llama-server's threads for the rewriter: one a fast core. On the Core Ultra 9 285H (6 fast cores of 16), the 4B's best of 4 on 218 words
/// took 104-105 s at 6 and 173-270 s at 12 while the processor was busy, 67 and 60 s when it was quiet.
pub fn rewriter_threads() -> usize {
    rewriter_threads_for(os::core_classes(), std::thread::available_parallelism().map_or(1, |n| n.get()))
}

/// The cores of the highest class, never more than all but 4 of the `logical` processors (the server's own count); not known: that count.
fn rewriter_threads_for(classes: Option<Vec<u8>>, logical: usize) -> usize {
    let before = logical.saturating_sub(4).max(1);
    let fast = classes.and_then(|c| c.iter().max().map(|top| c.iter().filter(|&x| x == top).count()));
    fast.map_or(before, |f| f.clamp(1, before))
}

/// Runs the test in a child process of this app (the models own this process's ONNX Runtime environment).
fn run_in_child() -> Option<Bench> {
    let mut cmd = std::process::Command::new(std::env::current_exe().ok()?);
    cmd.arg(CHILD_FLAG).arg(BENCH_THREADS.to_string());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000); // CREATE_NO_WINDOW
    let out = output_within(cmd, CHILD_TIME)?;
    out.status.success().then(|| serde_json::from_slice(&out.stdout).ok()).flatten()
}

/// How long the speed test's child gets: it takes about a second, so one that hangs (a driver, a locked-up runtime) is killed and the test reports no result.
const CHILD_TIME: Duration = Duration::from_secs(120);

/// What `cmd` prints if it ends within `limit`; None if it can't start or is killed for taking longer. (A small output only: it is read after the exit.)
fn output_within(mut cmd: std::process::Command, limit: Duration) -> Option<std::process::Output> {
    use std::io::Read;
    use std::process::Stdio;
    let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().ok()?;
    let _tracked = crate::quit::track(child.id()); // quitting kills it
    let deadline = Instant::now() + limit;
    let status = loop {
        if let Some(status) = child.try_wait().ok()? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    child.stdout.take()?.read_to_end(&mut stdout).ok()?;
    child.stderr.take()?.read_to_end(&mut stderr).ok()?;
    Some(std::process::Output { status, stdout, stderr })
}

#[derive(Serialize, Deserialize)]
struct Saved {
    version: String,
    machine: Machine,
    bench: Bench,
}

const FILE: &str = "speed-test.json";

/// The saved test, if it is for this machine and app version.
fn saved(dir: &Path, machine: &Machine, version: &str) -> Option<Bench> {
    let saved: Saved = serde_json::from_str(&std::fs::read_to_string(dir.join(FILE)).ok()?).ok()?;
    (saved.version == version && saved.machine == *machine).then_some(saved.bench)
}

/// The saved test and this machine as the status route sends them to the extension (no cards), or None: it never runs a test.
pub fn saved_json(dir: &Path) -> Option<serde_json::Value> {
    let machine = read_machine();
    let bench = saved(dir, &machine, env!("CARGO_PKG_VERSION"))?;
    // gpuGrammar: the grammar models run on a graphics card now, so the extension keeps its timings of the desktop's checks apart (its `@gpu` keys).
    Some(serde_json::json!({ "machine": machine, "bench": bench, "gpuGrammar": nitpicky_engine::gpu().is_some() }))
}

/// The saved test when it is for this machine and app version (and the writer didn't ask again), else a new run, saved unless
/// `busy` (a check is running: the numbers would be skewed) or it failed. The cards are always read fresh.
fn resolve(dir: &Path, busy: bool, again: bool, machine: Machine, cards: Vec<Card>, version: &str, run: impl FnOnce() -> Option<Bench>) -> SpeedResult {
    // One test at a time (the start-up one and a popup opened around then): the second waits, then finds the first's saved result.
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(bench) = saved(dir, &machine, version).filter(|_| !again) {
        return SpeedResult { machine, bench: Some(bench), cards, timings: Default::default(), gpu: Default::default() };
    }
    let bench = run();
    if let (Some(bench), false) = (bench, busy) {
        let saved = Saved { version: version.into(), machine: machine.clone(), bench };
        // A record only: if it can't be written the test just runs again next time.
        let _ = std::fs::create_dir_all(dir).and_then(|_| std::fs::write(dir.join(FILE), serde_json::to_string(&saved).unwrap_or_default()));
    }
    SpeedResult { machine, bench, cards, timings: Default::default(), gpu: Default::default() }
}

/// What the start-up speed test did.
#[derive(Debug, PartialEq)]
pub enum Startup {
    /// A saved result for this machine and version was there: nothing to do.
    Had,
    /// Battery saver is on: no test (it would wake the cores for nothing).
    BatterySaver,
    /// The processor never went quiet in the time given: no test (the popup's "Test again" is there to ask for one).
    NeverQuiet,
    /// The test ran and the machine got busy meanwhile: its numbers were thrown away.
    Rough,
    /// It ran in a quiet moment and the result is saved.
    Kept,
    /// The test couldn't run.
    Failed,
}

/// Waits until `load()` (the processor's share in use, 0 to 1, over the last half second) is under a quarter twice running, reading at most `tries`
/// times with `sleep` between. False: it never was.
pub fn wait_for_quiet(mut load: impl FnMut() -> f64, mut sleep: impl FnMut(Duration), tries: u32) -> bool {
    let mut before = false;
    for _ in 0..tries {
        let quiet = load() < 0.25;
        if quiet && before {
            return true;
        }
        before = quiet;
        sleep(Duration::from_secs(10));
    }
    false
}

/// The speed test a while after start: only when there is no saved result, battery saver is off and the processor goes quiet (`wait_quiet`), and the
/// result is not kept if the machine got busy while it ran (`quiet_after`).
fn startup_test(dir: &Path, machine: &Machine, version: &str, saver: bool, wait_quiet: impl FnOnce() -> bool, quiet_after: impl FnOnce() -> bool, run: impl FnOnce() -> Option<Bench>) -> Startup {
    if saved(dir, machine, version).is_some() {
        return Startup::Had;
    }
    if saver {
        return Startup::BatterySaver;
    }
    if !wait_quiet() {
        return Startup::NeverQuiet;
    }
    if resolve(dir, false, false, machine.clone(), vec![], version, run).bench.is_none() {
        return Startup::Failed;
    }
    if quiet_after() {
        return Startup::Kept;
    }
    let _ = std::fs::remove_file(dir.join(FILE)); // taken under load: the next ask tests again
    Startup::Rough
}

/// The start-up test as the app runs it: battery saver and the processor's load are read from Windows. Blocks for up to five minutes.
pub fn startup_speed_test(dir: &Path) -> Startup {
    startup_test(dir, &read_machine(), env!("CARGO_PKG_VERSION"), os::battery_saver(), || wait_for_quiet(os::cpu_load, std::thread::sleep, 30), || os::cpu_load() < 0.5, run_in_child)
}

/// The saved result, or a fresh run when there is none for this machine and app version. `busy`: a check is running, so a new run
/// is shown but not saved.
pub fn saved_or_run(state_dir: &Path, busy: bool) -> SpeedResult {
    SpeedResult { timings: Timings::load(state_dir).0, ..resolve(state_dir, busy, false, read_machine(), cards(), env!("CARGO_PKG_VERSION"), run_in_child) }
}

/// "Test again": always runs.
pub fn run_again(state_dir: &Path, busy: bool) -> SpeedResult {
    SpeedResult { timings: Timings::load(state_dir).0, ..resolve(state_dir, busy, true, read_machine(), cards(), env!("CARGO_PKG_VERSION"), run_in_child) }
}

/// Commands (the popup's model list): the saved or fresh result, and "Test again".
#[tauri::command(async)]
pub fn machine_info(file: tauri::State<'_, crate::commands::SettingsFile>, app: tauri::AppHandle) -> SpeedResult {
    SpeedResult { gpu: card_now(&app, &file), ..saved_or_run(file.0.parent().unwrap_or(Path::new(".")), crate::gpu_check::checking()) }
}

#[tauri::command(async)]
pub fn speed_test(file: tauri::State<'_, crate::commands::SettingsFile>, app: tauri::AppHandle) -> SpeedResult {
    SpeedResult { gpu: card_now(&app, &file), ..run_again(file.0.parent().unwrap_or(Path::new(".")), crate::gpu_check::checking()) }
}

/// `gpu_figures` for the settings as they are now.
fn card_now(app: &tauri::AppHandle, file: &crate::commands::SettingsFile) -> std::collections::BTreeMap<String, f64> {
    use tauri::Manager;
    let Some(state) = app.try_state::<crate::state::App>() else { return Default::default() };
    let clips = crate::gpu_run::shipped_clips().ok().filter(|c| !c.is_empty()).map_or(5.0, |c| c.iter().map(|x| x.len() as f64 / 16000.0).sum::<f64>() / c.len() as f64);
    gpu_figures(&state.settings(), &cards(), &crate::gpu_check::GpuChecks::load(file.0.parent().unwrap_or(Path::new("."))), env!("CARGO_PKG_VERSION"), clips)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A SMBIOS table (the RSMB layout: 8 header bytes, then the structures) with the given type 17 devices: (size in MB, memory type, speed).
    fn table(devices: &[(u16, u8, u16)]) -> Vec<u8> {
        let mut body = Vec::new();
        // A type 1 structure first (the walker must step over its strings), then the memory devices, then the end.
        body.extend([1u8, 8, 1, 0, 0, 1, 2, 3]);
        body.extend(b"Maker\0Product\0\0");
        for &(size, kind, speed) in devices {
            let mut d = vec![0u8; 0x22];
            d[0] = 17;
            d[1] = 0x22;
            d[0x0C..0x0E].copy_from_slice(&size.to_le_bytes());
            d[0x12] = kind;
            d[0x15..0x17].copy_from_slice(&speed.to_le_bytes());
            body.extend(d);
            body.extend([0u8, 0]);
        }
        body.extend([127u8, 4, 0, 0, 0, 0]);
        let mut t = vec![0u8, 3, 4, 0];
        t.extend((body.len() as u32).to_le_bytes());
        t.extend(body);
        t
    }

    #[test]
    fn the_grammar_takes_one_thread_a_core_from_4_to_12() {
        assert_eq!([None, Some(2), Some(6), Some(8), Some(16), Some(64)].map(threads_for), [4, 4, 6, 8, 12, 12]);
        assert_eq!(grammar_threads(), threads_for(read_machine().cores), "this computer's");
    }

    #[test]
    fn the_rewriter_takes_one_thread_a_fast_core_and_never_more_than_before() {
        let hybrid: Vec<u8> = [vec![1; 6], vec![0; 10]].concat(); // Core Ultra 9 285H: 6 fast cores, 10 efficient ones
        assert_eq!(rewriter_threads_for(Some(hybrid), 16), 6);
        assert_eq!(rewriter_threads_for(Some(vec![0; 8]), 16), 8, "cores all alike: one a core");
        assert_eq!(rewriter_threads_for(Some(vec![0; 4]), 8), 4);
        assert_eq!(rewriter_threads_for(Some(vec![0; 4]), 4), 1, "all but 4 logical processors, as before");
        assert_eq!(rewriter_threads_for(None, 16), 12, "not known: as before");
        assert!(rewriter_threads() >= 1);
    }

    #[test]
    fn smbios_type_17_memory_type_maps() {
        for (code, name) in [(26u8, "DDR4"), (34, "DDR5"), (30, "LPDDR4"), (35, "LPDDR5"), (99, "unknown")] {
            assert_eq!(memory_from_smbios(&table(&[(8192, code, 5600)])), (Some(name.to_string()), Some(5600)), "type {code}");
        }
        // An empty slot (size 0) comes first: the first populated device counts.
        assert_eq!(memory_from_smbios(&table(&[(0, 26, 2133), (16384, 34, 4800)])), (Some("DDR5".to_string()), Some(4800)));
        assert_eq!(memory_from_smbios(&table(&[(0, 26, 2133)])), (None, None));
        assert_eq!(memory_from_smbios(&[]), (None, None));
        assert_eq!(memory_from_smbios(&[0, 3, 4, 0, 255, 255, 255, 255, 17]), (None, None), "a cut table is not an error");
    }

    #[test]
    fn software_adapters_are_not_listed() {
        let adapter = |name: &str, mb: u64, software: bool| Adapter { name: name.into(), memory_mb: mb, shared_mb: 0, driver: String::new(), software };
        let listed = hardware_cards(vec![adapter("Microsoft Basic Render Driver", 0, true), adapter("NVIDIA GeForce RTX 4060", 8188, false), adapter("Intel(R) Arc(TM) 140T GPU", 128, false)]);
        // The DXGI index counts the software adapter too: DirectML's device_id is the position in the full list.
        assert_eq!(listed, vec![Card { name: "NVIDIA GeForce RTX 4060".into(), memory_mb: 8188, dxgi_index: 1, ..Card::default() }, Card { name: "Intel(R) Arc(TM) 140T GPU".into(), memory_mb: 128, dxgi_index: 2, ..Card::default() }]);
    }

    /// The adapter order changes after a driver update or a new monitor. The saved card is matched by name and memory;
    /// if it is gone the processor is used, never another card.
    #[test]
    fn a_saved_card_that_is_gone_falls_back_to_the_processor() {
        use crate::settings::{CardId, GpuChoice};
        let card = |name: &str, mb: u64, i: u32| Card { name: name.into(), memory_mb: mb, dxgi_index: i, ..Card::default() };
        let saved = GpuChoice { on: true, card: Some(CardId { name: "NVIDIA GeForce RTX 4060".into(), memory_mb: 8188 }) };
        let before = [card("Intel(R) Arc(TM) 140T GPU", 128, 0), card("NVIDIA GeForce RTX 4060", 8188, 1)];
        assert_eq!(resolve_card(&saved, &before), Some(1));
        // The order changed: the same card is found at its new place.
        let after = [card("NVIDIA GeForce RTX 4060", 8188, 0), card("Intel(R) Arc(TM) 140T GPU", 128, 1)];
        assert_eq!(resolve_card(&saved, &after), Some(0));
        // Gone, or a different card with the same name but another memory size: the processor.
        assert_eq!(resolve_card(&saved, &[card("Intel(R) Arc(TM) 140T GPU", 128, 0)]), None);
        assert_eq!(resolve_card(&saved, &[card("NVIDIA GeForce RTX 4060", 6144, 0)]), None);
        assert_eq!(resolve_card(&saved, &[]), None);
        // Off, or no card saved: the processor, whatever is installed.
        assert_eq!(resolve_card(&GpuChoice { on: false, ..saved.clone() }, &before), None);
        assert_eq!(resolve_card(&GpuChoice { on: true, card: None }, &before), None);
    }

    fn machine(cpu: &str) -> Machine {
        Machine { cpu: Some(cpu.into()), cores: Some(4), threads: 8, base_mhz: Some(1600), ram_gb: Some(8.0), mem_type: Some("DDR4".into()), mem_mhz: Some(2400) }
    }

    fn dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("nitpicky-machine-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    const BENCH: Bench = Bench { single: 10.0, multi: 20.0, mem_gbps: 5.0 };

    #[test]
    fn a_test_during_a_check_is_not_saved() {
        let d = dir("busy");
        let got = resolve(&d, true, false, machine("A"), vec![], "1", || Some(BENCH));
        assert_eq!(got.bench, Some(BENCH), "the busy result is still shown");
        assert!(!d.join("speed-test.json").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_failed_test_is_not_saved_and_shows_no_bench() {
        let d = dir("failed");
        assert_eq!(resolve(&d, false, false, machine("A"), vec![], "1", || None).bench, None);
        assert!(!d.join("speed-test.json").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Two asks for the speed test at once (the 30 s start-up one and a popup opened around then) run one child
    /// test, not two: the second waits for the first and then finds its saved result; "Test again" runs after, never beside.
    #[test]
    fn two_speed_tests_never_run_at_once() {
        use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
        let d = dir("one-at-a-time");
        let (now, most, runs) = (AtomicU32::new(0), AtomicU32::new(0), AtomicU32::new(0));
        let run = || {
            let n = now.fetch_add(1, SeqCst) + 1;
            most.fetch_max(n, SeqCst);
            runs.fetch_add(1, SeqCst);
            std::thread::sleep(Duration::from_millis(80));
            now.fetch_sub(1, SeqCst);
            Some(BENCH)
        };
        std::thread::scope(|t| {
            let (d, run) = (&d, &run);
            for _ in 0..2 {
                t.spawn(move || resolve(d, false, false, machine("A"), vec![], "1", run));
            }
            // "Test again" only once the first plain test is running: started first, it would run alone and both plain asks would then find
            // its saved result (one run, not two), which is right but not what this test is about. (It raced on a busy machine.)
            while runs.load(SeqCst) == 0 {
                std::thread::sleep(Duration::from_millis(5));
            }
            t.spawn(move || resolve(d, false, true, machine("A"), vec![], "1", run));
        });
        assert_eq!(most.load(SeqCst), 1, "one at a time");
        assert_eq!(runs.load(SeqCst), 2, "the second plain ask used the first's saved result; only the new test ran again");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// The start-up test waits for a quiet moment (the processor under a quarter used, twice in a row), and gives up after `tries`.
    #[test]
    fn the_startup_test_waits_for_a_quiet_moment() {
        let mut loads = vec![0.9, 0.5, 0.1, 0.6, 0.1, 0.2].into_iter();
        let mut slept = 0;
        assert!(wait_for_quiet(|| loads.next().unwrap(), |_| slept += 1, 10));
        assert_eq!(slept, 5, "it read 0.9 0.5 0.1 0.6 0.1 0.2: the last two are quiet");
        let mut slept = 0;
        assert!(!wait_for_quiet(|| 0.9, |_| slept += 1, 4), "never quiet: no test");
        assert_eq!(slept, 4);
    }

    /// The start-up test is skipped on battery saver or a machine that never goes quiet, and a result taken while the machine got busy is not kept.
    #[test]
    fn the_startup_test_skips_saver_and_load_and_keeps_only_a_quiet_result() {
        let d = dir("startup");
        let (m, ran) = (machine("A"), std::cell::Cell::new(0));
        let run = || {
            ran.set(ran.get() + 1);
            Some(BENCH)
        };
        assert_eq!(startup_test(&d, &m, "1", true, || true, || true, run), Startup::BatterySaver);
        assert_eq!(startup_test(&d, &m, "1", false, || false, || true, run), Startup::NeverQuiet);
        assert_eq!(ran.get(), 0, "no test ran on battery saver or under load");
        assert_eq!(startup_test(&d, &m, "1", false, || true, || false, run), Startup::Rough);
        assert_eq!(ran.get(), 1);
        assert!(!d.join("speed-test.json").exists(), "a result taken while the machine got busy isn't kept");
        assert_eq!(startup_test(&d, &m, "1", false, || true, || true, run), Startup::Kept);
        assert!(d.join("speed-test.json").exists());
        assert_eq!(startup_test(&d, &m, "1", true, || false, || false, run), Startup::Had, "a saved result needs none of it");
        assert_eq!(ran.get(), 2);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_saved_result_is_reused_until_the_machine_changes() {
        let d = dir("reuse");
        let runs = std::cell::Cell::new(0);
        let run = || {
            runs.set(runs.get() + 1);
            Some(Bench { single: runs.get() as f64, ..BENCH })
        };
        let first = resolve(&d, false, false, machine("A"), vec![], "1", run);
        assert_eq!((runs.get(), first.bench.unwrap().single), (1, 1.0));
        assert!(d.join("speed-test.json").exists());
        // The same machine and version: the saved one, no run (the cards are always read fresh).
        let card = Card { name: "X".into(), memory_mb: 1, dxgi_index: 0, ..Card::default() };
        let again = resolve(&d, false, false, machine("A"), vec![card.clone()], "1", run);
        assert_eq!((runs.get(), again.bench.unwrap().single, again.cards), (1, 1.0, vec![card]));
        // While a check runs the saved result is still good.
        assert_eq!(resolve(&d, true, false, machine("A"), vec![], "1", run).bench.unwrap().single, 1.0);
        // A new machine, a new app version, or "Test again": it runs.
        assert_eq!(resolve(&d, false, false, machine("B"), vec![], "1", run).bench.unwrap().single, 2.0);
        assert_eq!(resolve(&d, false, false, machine("B"), vec![], "2", run).bench.unwrap().single, 3.0);
        assert_eq!(resolve(&d, false, true, machine("B"), vec![], "2", run).bench.unwrap().single, 4.0);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_status_reads_the_saved_result_and_never_runs_one() {
        let d = dir("status");
        assert_eq!(saved(&d, &machine("A"), "1"), None, "nothing saved yet");
        resolve(&d, false, false, machine("A"), vec![], "1", || Some(BENCH));
        assert_eq!(saved(&d, &machine("A"), "1"), Some(BENCH));
        assert_eq!(saved(&d, &machine("B"), "1"), None);
        assert_eq!(saved(&d, &machine("A"), "2"), None);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn only_the_last_20_timings_are_kept_and_no_text() {
        let d = dir("timings");
        let mut t = Timings::load(&d);
        assert!(t.0.is_empty(), "a missing file is no timings");
        for i in 0..25 {
            t.add("standard", i as f64 / 100.0);
        }
        t.add("light", 0.07);
        t.add("light", f64::NAN);
        t.add("light", -1.0);
        t.save(&d);
        let text = std::fs::read_to_string(d.join("timings.json")).unwrap();
        let back = Timings::load(&d);
        assert_eq!(back.0["standard"].len(), 20);
        assert_eq!((back.0["standard"][0], back.0["standard"][19]), (0.05, 0.24), "the newest 20");
        assert_eq!(back.0["light"], vec![0.07], "a time that is not a time is dropped");
        // Model ids and seconds only: nothing that was checked.
        assert_eq!(serde_json::from_str::<serde_json::Value>(&text).unwrap().as_object().unwrap().keys().cloned().collect::<Vec<_>>(), ["light", "standard"]);
        std::fs::write(d.join("timings.json"), "not json").unwrap();
        assert!(Timings::load(&d).0.is_empty(), "an unreadable file is no timings");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// An integrated card (128 MB of its own, the rest borrowed from the system) is judged by what it can borrow; a card with its own memory by that.
    #[test]
    fn an_integrated_card_counts_the_memory_it_shares() {
        let arc = Card { name: "Intel(R) Arc(TM) 140T GPU".into(), memory_mb: 128, shared_mb: 16000, ..Card::default() };
        let discrete = Card { name: "NVIDIA GeForce RTX 4060".into(), memory_mb: 8188, shared_mb: 16000, ..Card::default() };
        assert_eq!((arc.usable_mb(), discrete.usable_mb()), (16128, 8188));
    }

    /// The speed test's child that never finishes is killed at the limit and gives no result, and one that finishes gives its output.
    #[test]
    fn a_child_that_hangs_is_killed_at_the_limit() {
        let mut slow = std::process::Command::new("ping");
        slow.args(["-n", "30", "127.0.0.1"]);
        let start = Instant::now();
        assert!(output_within(slow, Duration::from_millis(300)).is_none());
        assert!(start.elapsed() < Duration::from_secs(5), "it didn't wait for the child: {:?}", start.elapsed());
        let mut quick = std::process::Command::new("cmd");
        quick.args(["/C", "echo hi"]);
        let out = output_within(quick, Duration::from_secs(20)).expect("a quick command ends in time");
        assert!(out.status.success() && String::from_utf8_lossy(&out.stdout).contains("hi"));
    }

    /// A time taken on the card is kept apart from the processor's, under the key of the device that ran it.
    #[test]
    fn a_card_timing_is_kept_under_its_own_key() {
        assert_eq!(timing_key("standard", None), "standard");
        assert_eq!(timing_key("standard", Some(1)), "standard@gpu");
        let d = dir("gpu-key");
        Timings::record(&d, &timing_key("light", None), 0.07);
        Timings::record(&d, &timing_key("light", Some(0)), 0.31);
        let t = Timings::load(&d).0;
        assert_eq!((t["light"].clone(), t["light@gpu"].clone()), (vec![0.07], vec![0.31]));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// What the card shows for a model it runs: the check's seconds (per sentence; dictation per 10 s of speech), only for the section that is in use.
    #[test]
    fn the_card_figures_are_the_checks_seconds_for_what_is_in_use() {
        use crate::gpu_check::{GpuChecks, GpuVerdict, Section};
        use crate::settings::{CardId, GpuChoice, GrammarModel, Settings};
        let _one = crate::gpu_check::SERIAL.lock().unwrap_or_else(|e| e.into_inner()); // the fallback notes are the process's
        let arc = Card { name: "Intel(R) Arc(TM) 140T GPU".into(), memory_mb: 128, dxgi_index: 0, driver: "1".into(), ..Card::default() };
        let on = GpuChoice { on: true, card: Some(CardId { name: arc.name.clone(), memory_mb: 128 }) };
        let pass = |gpu_s: f64| GpuVerdict::Passed { cpu_s: 1.0, gpu_s, slower: false };
        let mut checks = GpuChecks::default();
        checks.remember(Section::Grammar, "standard", &arc, "1.0", &pass(0.31));
        checks.remember(Section::Dictation, "m1", &arc, "1.0", &pass(2.0));
        let s = Settings { grammar_gpu: on.clone(), dictation_gpu: on.clone(), grammar_model: GrammarModel::Standard, dictation: crate::settings::Dictation { model: "m1".into(), ..Settings::default().dictation }, ..Settings::default() };
        let got = gpu_figures(&s, &[arc.clone()], &checks, "1.0", 4.0);
        assert_eq!(got, std::collections::BTreeMap::from([("standard".to_string(), 0.31), ("m1".to_string(), 5.0)]), "dictation: 2 s a 4 s clip is 5 s for 10 s of speech");
        let off = Settings { grammar_gpu: GpuChoice::default(), ..s.clone() };
        assert!(!gpu_figures(&off, &[arc.clone()], &checks, "1.0", 4.0).contains_key("standard"), "an off switch shows nothing");
        assert!(gpu_figures(&s, &[arc], &GpuChecks::default(), "1.0", 4.0).is_empty(), "a switch with no current pass isn't on the card");
        assert!(gpu_figures(&s, &[], &checks, "1.0", 4.0).is_empty(), "nor is a card that is gone");
    }

    #[test]
    fn the_shapes_match_the_typescript_module() {
        let r = SpeedResult { machine: machine("A"), bench: Some(BENCH), cards: vec![Card { name: "X".into(), memory_mb: 8192, dxgi_index: 1, ..Card::default() }], timings: std::collections::BTreeMap::from([("light".to_string(), vec![0.07])]), gpu: Default::default() };
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(v["machine"]["baseMhz"], 1600);
        assert_eq!(v["machine"]["memType"], "DDR4");
        assert_eq!(v["machine"]["ramGb"], 8.0);
        assert_eq!(v["bench"]["memGbps"], 5.0);
        assert_eq!(v["cards"][0]["memoryMb"], 8192);
        assert_eq!(v["cards"][0]["dxgiIndex"], 1);
        assert_eq!(v["timings"]["light"][0], 0.07);
    }

    // The test itself runs in tests/speed_bench.rs, in a process of its own: ONNX Runtime allows one environment per process, and
    // this test binary holds the engine's.

    #[test]
    #[ignore = "reads this computer and runs the test in this process, so run it alone: --ignored --nocapture print_this_machine"]
    fn print_this_machine() {
        println!("{}", serde_json::to_string_pretty(&read_machine()).unwrap());
        println!("{}", serde_json::to_string_pretty(&cards()).unwrap());
        for threads in [1, 2, 4, 16] {
            let start = std::time::Instant::now();
            println!("bench at {threads} threads: {:?} in {:?}", bench(GRAPH, threads), start.elapsed());
        }
        let start = std::time::Instant::now();
        println!("copy {} GB/s in {:?}", copy_gbps(), start.elapsed());
    }
}
