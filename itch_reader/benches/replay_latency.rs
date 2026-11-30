//! End-to-end replay benchmark with per-message latency distribution and
//! resource usage.
//!
//! Run with:
//!   cargo bench --bench replay_latency                         # default: ../ITCH/20190730.BX_ITCH_50
//!   cargo bench --bench replay_latency -- --file <path>        # any framed ITCH 5.0 file
//!   cargo bench --bench replay_latency -- --limit 50000000     # stop after N messages
//!   cargo bench --bench replay_latency -- --synthetic 5000000  # no file needed
//!
//! For lower jitter, pin to an isolated core:
//!   taskset -c 3 cargo bench --bench replay_latency
//!
//! Two passes are made over the data, each with a fresh `BookManager`:
//!   1. Latency pass – every message is timed with the TSC (via `quanta`), split into
//!      framing+decode and apply, and recorded in HDR histograms (overall, per
//!      message type and per time window). Heap, RSS, page-fault and
//!      context-switch counters are also captured.
//!   2. Throughput pass – the same loop with no per-message instrumentation, so
//!      msgs/s and MB/s are not inflated by timer overhead.

mod common;

use std::{
    alloc::{GlobalAlloc, Layout, System},
    cmp::Reverse,
    collections::BinaryHeap,
    fs::File,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering::Relaxed},
    time::Instant,
};

use anyhow::{Context, Result};
use clap::Parser;
use hdrhistogram::Histogram;
use itch_reader::{
    book::BookManager, cursor::Cursor, protocol::Message, source::framing::read_message_block,
};
use memmap2::{Mmap, MmapOptions};

// ---------------------------------------------------------------------------
// Counting allocator
// ---------------------------------------------------------------------------

struct CountingAlloc;

static ALLOCS: AtomicU64 = AtomicU64::new(0);
static DEALLOCS: AtomicU64 = AtomicU64::new(0);
static REALLOCS: AtomicU64 = AtomicU64::new(0);
static BYTES_ALLOCATED: AtomicU64 = AtomicU64::new(0);
static LIVE_BYTES: AtomicU64 = AtomicU64::new(0);
static PEAK_BYTES: AtomicU64 = AtomicU64::new(0);

#[inline]
fn on_grow(by: u64) {
    BYTES_ALLOCATED.fetch_add(by, Relaxed);
    let now = LIVE_BYTES.fetch_add(by, Relaxed) + by;
    PEAK_BYTES.fetch_max(now, Relaxed);
}

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(layout) };
        if !p.is_null() {
            ALLOCS.fetch_add(1, Relaxed);
            on_grow(layout.size() as u64);
        }
        p
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let p = unsafe { System.alloc_zeroed(layout) };
        if !p.is_null() {
            ALLOCS.fetch_add(1, Relaxed);
            on_grow(layout.size() as u64);
        }
        p
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) };
        DEALLOCS.fetch_add(1, Relaxed);
        LIVE_BYTES.fetch_sub(layout.size() as u64, Relaxed);
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let p = unsafe { System.realloc(ptr, layout, new_size) };
        if !p.is_null() {
            REALLOCS.fetch_add(1, Relaxed);
            let (old, new) = (layout.size() as u64, new_size as u64);
            if new >= old {
                on_grow(new - old);
            } else {
                LIVE_BYTES.fetch_sub(old - new, Relaxed);
            }
        }
        p
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

#[derive(Clone, Copy, Default)]
struct HeapSnap {
    allocs: u64,
    deallocs: u64,
    reallocs: u64,
    bytes_allocated: u64,
    live: u64,
}

fn heap_snap() -> HeapSnap {
    HeapSnap {
        allocs: ALLOCS.load(Relaxed),
        deallocs: DEALLOCS.load(Relaxed),
        reallocs: REALLOCS.load(Relaxed),
        bytes_allocated: BYTES_ALLOCATED.load(Relaxed),
        live: LIVE_BYTES.load(Relaxed),
    }
}

fn reset_heap_peak() {
    PEAK_BYTES.store(LIVE_BYTES.load(Relaxed), Relaxed);
}

// ---------------------------------------------------------------------------
// /proc/self readers (Linux)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Default)]
struct ProcSnap {
    rss_kb: u64,
    hwm_kb: u64,
    rss_anon_kb: u64,
    rss_file_kb: u64,
    minflt: u64,
    majflt: u64,
    vol_ctxt: u64,
    invol_ctxt: u64,
}

fn proc_snap() -> ProcSnap {
    let mut s = ProcSnap::default();
    if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
        for line in status.lines() {
            let mut it = line.split_whitespace();
            let (Some(key), Some(val)) = (it.next(), it.next()) else { continue };
            let v: u64 = val.parse().unwrap_or(0);
            match key {
                "VmRSS:" => s.rss_kb = v,
                "VmHWM:" => s.hwm_kb = v,
                "RssAnon:" => s.rss_anon_kb = v,
                "RssFile:" => s.rss_file_kb = v,
                "voluntary_ctxt_switches:" => s.vol_ctxt = v,
                "nonvoluntary_ctxt_switches:" => s.invol_ctxt = v,
                _ => {}
            }
        }
    }
    // /proc/self/stat: fields after the ")" of comm; minflt is field 10, majflt field 12.
    if let Ok(stat) = std::fs::read_to_string("/proc/self/stat") {
        if let Some(rest) = stat.rsplit_once(')').map(|(_, r)| r) {
            let f: Vec<&str> = rest.split_whitespace().collect();
            // rest starts at field 3 (state), so field N is f[N - 3].
            s.minflt = f.get(7).and_then(|v| v.parse().ok()).unwrap_or(0);
            s.majflt = f.get(9).and_then(|v| v.parse().ok()).unwrap_or(0);
        }
    }
    s
}

// ---------------------------------------------------------------------------
// CLI
// ---------------------------------------------------------------------------

#[derive(Parser, Debug)]
#[command(about = "ITCH replay latency / resource benchmark")]
struct Args {
    /// Framed ITCH 5.0 file. Defaults to ../ITCH/20190730.BX_ITCH_50 if present.
    #[arg(long)]
    file: Option<PathBuf>,

    /// Use a synthetic stream of N order messages instead of a file.
    #[arg(long)]
    synthetic: Option<usize>,

    /// Stop after this many messages.
    #[arg(long)]
    limit: Option<u64>,

    /// How many of the slowest individual messages to list.
    #[arg(long, default_value_t = 10)]
    top: usize,

    /// Number of time windows in the latency-over-time table.
    #[arg(long, default_value_t = 10)]
    windows: u64,

    /// Don't pre-fault the mmap'd file (page faults will then land inside measured messages).
    #[arg(long)]
    no_prefault: bool,

    /// Subtract the calibrated mean timer overhead from every latency sample.
    /// Off by default: on CPUs with a coarse TSC (e.g. AMD Zen, ~10 ns steps) per-sample
    /// subtraction clamps cheap messages to 0 and distorts low percentiles.
    #[arg(long)]
    subtract_overhead: bool,

    /// Skip the un-instrumented throughput pass.
    #[arg(long)]
    skip_throughput: bool,

    /// Passed by `cargo bench`; ignored.
    #[arg(long, hide = true)]
    bench: bool,
}

enum Data {
    Mapped(Mmap),
    Owned(Vec<u8>),
}

impl Data {
    fn bytes(&self) -> &[u8] {
        match self {
            Data::Mapped(m) => m,
            Data::Owned(v) => v,
        }
    }
}

// ---------------------------------------------------------------------------
// Formatting helpers
// ---------------------------------------------------------------------------

fn fmt_ns(ns: f64) -> String {
    if ns < 1_000.0 {
        format!("{ns:.0} ns")
    } else if ns < 1_000_000.0 {
        format!("{:.2} µs", ns / 1e3)
    } else if ns < 1_000_000_000.0 {
        format!("{:.2} ms", ns / 1e6)
    } else {
        format!("{:.2} s", ns / 1e9)
    }
}

fn fmt_bytes(b: f64) -> String {
    const K: f64 = 1024.0;
    if b < K {
        format!("{b:.0} B")
    } else if b < K * K {
        format!("{:.1} KiB", b / K)
    } else if b < K * K * K {
        format!("{:.1} MiB", b / (K * K))
    } else {
        format!("{:.2} GiB", b / (K * K * K))
    }
}

fn fmt_count(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn type_name(t: u8) -> &'static str {
    match t {
        b'S' => "System Event",
        b'R' => "Stock Directory",
        b'H' => "Trading Action",
        b'Y' => "Reg SHO",
        b'L' => "Market Participant Pos",
        b'V' => "MWCB Decline Level",
        b'W' => "MWCB Status",
        b'K' => "IPO Quoting Period",
        b'J' => "LULD Auction Collar",
        b'h' => "Operational Halt",
        b'A' => "Add Order",
        b'F' => "Add Order (MPID)",
        b'E' => "Order Executed",
        b'C' => "Order Executed w/ Price",
        b'X' => "Order Cancel",
        b'D' => "Order Delete",
        b'U' => "Order Replace",
        b'P' => "Trade (non-cross)",
        b'Q' => "Cross Trade",
        b'B' => "Broken Trade",
        b'I' => "NOII",
        b'N' => "RPII",
        b'O' => "DLCR",
        _ => "Unknown",
    }
}

fn new_hist() -> Histogram<u64> {
    // 1 ns .. 60 s at 3 significant digits.
    Histogram::new_with_bounds(1, 60_000_000_000, 3).unwrap()
}

fn print_dist_header() {
    println!(
        "  {:<28} {:>14} {:>10} {:>10} {:>10} {:>10} {:>10} {:>10} {:>10}",
        "", "count", "mean", "p50", "p90", "p99", "p99.9", "p99.99", "max"
    );
}

fn print_dist(label: &str, h: &Histogram<u64>) {
    println!(
        "  {:<28} {:>14} {:>10} {:>10} {:>10} {:>10} {:>10} {:>10} {:>10}",
        label,
        fmt_count(h.len()),
        fmt_ns(h.mean()),
        fmt_ns(h.value_at_quantile(0.50) as f64),
        fmt_ns(h.value_at_quantile(0.90) as f64),
        fmt_ns(h.value_at_quantile(0.99) as f64),
        fmt_ns(h.value_at_quantile(0.999) as f64),
        fmt_ns(h.value_at_quantile(0.9999) as f64),
        fmt_ns(h.max() as f64),
    );
}

// ---------------------------------------------------------------------------
// Benchmark
// ---------------------------------------------------------------------------

struct TimerCalibration {
    /// Mean cost of one interval measurement (two back-to-back reads), in ns. Averaging
    /// over many samples removes the quantization error, so this is accurate even when
    /// the resolution is coarse.
    mean_overhead_ns: f64,
    /// Smallest non-zero step observed between two reads: the effective resolution.
    resolution_ns: u64,
}

fn calibrate_timer(clock: &quanta::Clock) -> TimerCalibration {
    const N: u64 = 2_000_000;
    let mut sum = 0u64;
    let mut resolution = u64::MAX;
    for _ in 0..N {
        let a = clock.raw();
        let b = clock.raw();
        let d = clock.delta_as_nanos(a, b);
        sum += d;
        if d > 0 {
            resolution = resolution.min(d);
        }
    }
    TimerCalibration {
        mean_overhead_ns: sum as f64 / N as f64,
        resolution_ns: if resolution == u64::MAX { 1 } else { resolution },
    }
}

/// `cfg(overflow_checks)` is unstable, so detect it at runtime.
fn overflow_checks_enabled() -> bool {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let overflowed = std::panic::catch_unwind(|| {
        let x: u8 = std::hint::black_box(u8::MAX);
        x + std::hint::black_box(1)
    })
    .is_err();
    std::panic::set_hook(prev);
    overflowed
}

fn count_messages(bytes: &[u8], limit: u64) -> Result<u64> {
    let mut cur = Cursor::new(bytes);
    let mut n = 0;
    while !cur.is_empty() && n < limit {
        read_message_block(&mut cur)?;
        n += 1;
    }
    Ok(n)
}

fn main() -> Result<()> {
    let args = Args::parse();
    let limit = args.limit.unwrap_or(u64::MAX);
    let proc_start = proc_snap();

    // ---- Load input --------------------------------------------------------
    let default_file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../ITCH/20190730.BX_ITCH_50");
    let (data, source_desc) = match (&args.synthetic, &args.file) {
        (Some(n), _) => (
            Data::Owned(common::synthetic_stream(500, *n, 50_000, 0x5EED)),
            format!("synthetic stream ({} order msgs, 500 stocks)", fmt_count(*n as u64)),
        ),
        (None, file) => {
            let path = file.clone().unwrap_or(default_file);
            if !path.exists() {
                eprintln!(
                    "{} not found; falling back to a synthetic stream (pass --file <path> to use real data)",
                    path.display()
                );
                let n = 5_000_000;
                (
                    Data::Owned(common::synthetic_stream(500, n, 50_000, 0x5EED)),
                    format!("synthetic stream ({} order msgs, 500 stocks)", fmt_count(n as u64)),
                )
            } else {
                let f = File::open(&path).with_context(|| format!("opening {}", path.display()))?;
                let t = Instant::now();
                let mut opts = MmapOptions::new();
                if !args.no_prefault {
                    opts.populate();
                }
                let mmap = unsafe { opts.map(&f)? };
                if !args.no_prefault {
                    // Touch every page so no page fault lands inside a measured message.
                    let mut sum = 0u64;
                    for page in mmap.chunks(4096) {
                        sum = sum.wrapping_add(page[0] as u64);
                    }
                    std::hint::black_box(sum);
                    eprintln!("pre-faulted {} in {:.2?}", fmt_bytes(mmap.len() as f64), t.elapsed());
                }
                (Data::Mapped(mmap), path.display().to_string())
            }
        }
    };
    let bytes = data.bytes();

    let clock = quanta::Clock::new();
    let timer = calibrate_timer(&clock);
    let ovh = if args.subtract_overhead {
        timer.mean_overhead_ns.round() as u64
    } else {
        0
    };

    // Needed up front to size the time windows.
    let total_msgs = count_messages(bytes, limit)?;
    let window_len = total_msgs.div_ceil(args.windows.max(1)).max(1);

    println!("=====================================================================");
    println!(" ITCH replay benchmark");
    println!("=====================================================================");
    println!("  source           : {source_desc}");
    println!("  input size       : {}", fmt_bytes(bytes.len() as f64));
    println!("  messages         : {}", fmt_count(total_msgs));
    println!(
        "  timer            : quanta (TSC), resolution ≈ {} ns, mean overhead ≈ {:.1} ns/interval ({})",
        timer.resolution_ns,
        timer.mean_overhead_ns,
        if args.subtract_overhead {
            "subtracted from samples"
        } else {
            "included in samples"
        }
    );
    if timer.resolution_ns > 5 {
        println!(
            "                     note: percentiles are quantized to ~{} ns steps; means are not",
            timer.resolution_ns
        );
    }
    println!(
        "  build            : overflow-checks={}, debug_assertions={}",
        overflow_checks_enabled(),
        cfg!(debug_assertions)
    );

    // ---- Pass 1: latency ---------------------------------------------------
    let heap_before_book = heap_snap();
    let mut book = BookManager::new();
    let heap_after_book = heap_snap();

    let mut h_total = new_hist();
    let mut h_decode = new_hist();
    let mut h_apply = new_hist();
    let mut h_alloc_msgs = new_hist(); // latency of messages that hit the allocator
    let mut h_noalloc_msgs = new_hist();
    let mut by_type: Vec<Option<Histogram<u64>>> = (0..256).map(|_| None).collect();
    let mut allocating_by_type = [0u64; 256];
    let mut h_window = new_hist();
    let mut window_rows: Vec<(u64, usize, u64, Histogram<u64>)> = Vec::new();
    let mut slowest: BinaryHeap<Reverse<(u64, u64, u8)>> = BinaryHeap::new();
    let mut peak_live_orders = 0usize;

    reset_heap_peak();
    let heap_start = heap_snap();
    let proc_before = proc_snap();
    let wall = Instant::now();

    let mut cur = Cursor::new(bytes);
    let mut idx: u64 = 0;
    while !cur.is_empty() && idx < limit {
        let allocs_before = ALLOCS.load(Relaxed) + REALLOCS.load(Relaxed);

        let t0 = clock.raw();
        let block = read_message_block(&mut cur)?;
        let msg = Message::decode(block)
            .map_err(|e| anyhow::anyhow!("decode error at message #{idx}: {e}"))?;
        let t1 = clock.raw();
        book.apply(msg)
            .map_err(|e| anyhow::anyhow!("book error at message #{idx}: {e}"))?;
        let t2 = clock.raw();

        let allocated = ALLOCS.load(Relaxed) + REALLOCS.load(Relaxed) != allocs_before;
        let msg_type = block[0];
        let d = clock.delta_as_nanos(t0, t1).saturating_sub(ovh);
        let a = clock.delta_as_nanos(t1, t2).saturating_sub(ovh);
        let total = d + a;

        h_decode.saturating_record(d);
        h_apply.saturating_record(a);
        h_total.saturating_record(total);
        h_window.saturating_record(total);
        by_type[msg_type as usize]
            .get_or_insert_with(new_hist)
            .saturating_record(total);
        if allocated {
            allocating_by_type[msg_type as usize] += 1;
            h_alloc_msgs.saturating_record(total);
        } else {
            h_noalloc_msgs.saturating_record(total);
        }

        if slowest.len() < args.top {
            slowest.push(Reverse((total, idx, msg_type)));
        } else if args.top > 0 && total > slowest.peek().unwrap().0.0 {
            slowest.pop();
            slowest.push(Reverse((total, idx, msg_type)));
        }

        let live = book.live_orders();
        peak_live_orders = peak_live_orders.max(live);

        idx += 1;
        if idx % window_len == 0 || idx == total_msgs {
            window_rows.push((idx, live, LIVE_BYTES.load(Relaxed), h_window.clone()));
            h_window.reset();
        }
    }

    let elapsed = wall.elapsed();
    let proc_after = proc_snap();
    let heap_end = heap_snap();
    let heap_peak = PEAK_BYTES.load(Relaxed);
    let n = idx;

    // ---- Report: latency ---------------------------------------------------
    println!();
    println!("---------------------------------------------------------------------");
    println!(" Per-message latency (pass 1, instrumented)");
    println!("---------------------------------------------------------------------");
    print_dist_header();
    print_dist("framing + decode", &h_decode);
    print_dist("book apply", &h_apply);
    print_dist("total (decode + apply)", &h_total);
    print_dist("  msgs that allocated", &h_alloc_msgs);
    print_dist("  msgs that did not allocate", &h_noalloc_msgs);

    println!();
    println!(" By message type (total latency):");
    println!(
        "  {:<28} {:>14} {:>7} {:>10} {:>10} {:>10} {:>10} {:>10} {:>9}",
        "type", "count", "share", "mean", "p50", "p99", "p99.9", "max", "alloc %"
    );
    let mut types: Vec<(u8, &Histogram<u64>)> = by_type
        .iter()
        .enumerate()
        .filter_map(|(t, h)| h.as_ref().map(|h| (t as u8, h)))
        .collect();
    types.sort_by_key(|(_, h)| Reverse(h.len()));
    for (t, h) in types {
        println!(
            "  {:<28} {:>14} {:>6.2}% {:>10} {:>10} {:>10} {:>10} {:>10} {:>8.2}%",
            format!("{} {}", t as char, type_name(t)),
            fmt_count(h.len()),
            100.0 * h.len() as f64 / n as f64,
            fmt_ns(h.mean()),
            fmt_ns(h.value_at_quantile(0.50) as f64),
            fmt_ns(h.value_at_quantile(0.99) as f64),
            fmt_ns(h.value_at_quantile(0.999) as f64),
            fmt_ns(h.max() as f64),
            100.0 * allocating_by_type[t as usize] as f64 / h.len() as f64,
        );
    }

    println!();
    println!(" Latency over time (each window ≈ {} msgs):", fmt_count(window_len));
    println!(
        "  {:>8} {:>14} {:>12} {:>11} {:>10} {:>10} {:>10} {:>10}",
        "window", "up to msg #", "live orders", "live heap", "p50", "p99", "p99.9", "max"
    );
    for (i, (upto, live, heap, h)) in window_rows.iter().enumerate() {
        println!(
            "  {:>8} {:>14} {:>12} {:>11} {:>10} {:>10} {:>10} {:>10}",
            i + 1,
            fmt_count(*upto),
            fmt_count(*live as u64),
            fmt_bytes(*heap as f64),
            fmt_ns(h.value_at_quantile(0.50) as f64),
            fmt_ns(h.value_at_quantile(0.99) as f64),
            fmt_ns(h.value_at_quantile(0.999) as f64),
            fmt_ns(h.max() as f64),
        );
    }

    if args.top > 0 {
        println!();
        println!(" {} slowest messages:", slowest.len());
        let mut v: Vec<_> = slowest.into_iter().map(|Reverse(x)| x).collect();
        v.sort_by_key(|x| Reverse(x.0));
        for (ns, i, t) in v {
            println!(
                "  #{:<14} {:<28} {:>10}",
                fmt_count(i),
                format!("{} {}", t as char, type_name(t)),
                fmt_ns(ns as f64)
            );
        }
    }

    // ---- Report: resources -------------------------------------------------
    let allocs = heap_end.allocs - heap_start.allocs;
    let reallocs = heap_end.reallocs - heap_start.reallocs;
    let deallocs = heap_end.deallocs - heap_start.deallocs;
    println!();
    println!("---------------------------------------------------------------------");
    println!(" Memory & OS (pass 1)");
    println!("---------------------------------------------------------------------");
    println!(
        "  BookManager::new() heap        : {}",
        fmt_bytes((heap_after_book.live - heap_before_book.live) as f64)
    );
    println!("  heap live at end               : {}", fmt_bytes(heap_end.live as f64));
    println!("  heap peak during replay        : {}", fmt_bytes(heap_peak as f64));
    println!(
        "  allocations / reallocs / frees : {} / {} / {}",
        fmt_count(allocs),
        fmt_count(reallocs),
        fmt_count(deallocs)
    );
    println!(
        "  allocator calls per message    : {:.4}  ({:.2}% of messages hit the allocator)",
        (allocs + reallocs) as f64 / n as f64,
        100.0 * h_alloc_msgs.len() as f64 / n as f64
    );
    println!(
        "  bytes allocated (cumulative)   : {}",
        fmt_bytes((heap_end.bytes_allocated - heap_start.bytes_allocated) as f64)
    );
    println!(
        "  RSS now / peak (VmHWM)         : {} / {}",
        fmt_bytes(proc_after.rss_kb as f64 * 1024.0),
        fmt_bytes(proc_after.hwm_kb as f64 * 1024.0)
    );
    println!(
        "  RSS anon / file-backed         : {} / {}   (file-backed = mmap'd input)",
        fmt_bytes(proc_after.rss_anon_kb as f64 * 1024.0),
        fmt_bytes(proc_after.rss_file_kb as f64 * 1024.0)
    );
    println!(
        "  RSS anon growth since start    : {}",
        fmt_bytes(proc_after.rss_anon_kb.saturating_sub(proc_start.rss_anon_kb) as f64 * 1024.0)
    );
    println!(
        "  page faults (minor / major)    : {} / {}",
        fmt_count(proc_after.minflt - proc_before.minflt),
        fmt_count(proc_after.majflt - proc_before.majflt)
    );
    println!(
        "  context switches (vol / invol) : {} / {}",
        fmt_count(proc_after.vol_ctxt - proc_before.vol_ctxt),
        fmt_count(proc_after.invol_ctxt - proc_before.invol_ctxt)
    );

    println!();
    println!(" Book state at end:");
    println!("  live orders (end / peak)       : {} / {}", fmt_count(book.live_orders() as u64), fmt_count(peak_live_orders as u64));
    println!("  active order books             : {}", fmt_count(book.active_books() as u64));
    println!("  non-empty price levels         : {}", fmt_count(book.price_levels() as u64));
    println!(
        "  instrumented wall time         : {:.3?}  ({:.1} ns/msg incl. instrumentation)",
        elapsed,
        elapsed.as_nanos() as f64 / n as f64
    );
    drop(book);

    // ---- Pass 2: throughput ------------------------------------------------
    if !args.skip_throughput {
        let mut book = BookManager::new();
        let mut consumed_bytes = 0usize;
        let t = Instant::now();
        let mut cur = Cursor::new(bytes);
        let mut i = 0u64;
        while !cur.is_empty() && i < limit {
            let block = read_message_block(&mut cur)?;
            consumed_bytes += block.len() + 2;
            book.apply(Message::decode(block)?)?;
            i += 1;
        }
        let el = t.elapsed();
        std::hint::black_box(&book);
        let secs = el.as_secs_f64();

        println!();
        println!("---------------------------------------------------------------------");
        println!(" Throughput (pass 2, un-instrumented)");
        println!("---------------------------------------------------------------------");
        println!("  wall time                      : {el:.3?}");
        println!("  messages / second              : {}", fmt_count((i as f64 / secs) as u64));
        println!("  mean time per message          : {}", fmt_ns(el.as_nanos() as f64 / i as f64));
        println!(
            "  input bandwidth                : {}/s",
            fmt_bytes(consumed_bytes as f64 / secs)
        );
    }

    Ok(())
}
