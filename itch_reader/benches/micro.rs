//! Criterion micro-benchmarks: statistically robust per-message timings.
//!
//! Run with:  cargo bench --bench micro
//! HTML report: target/criterion/report/index.html
//!
//! Groups:
//!   decode/*    – `Message::decode` alone, one benchmark per ITCH message type.
//!   apply/*     – decode + `BookManager::apply` for each book operation, measured in
//!                 steady state against a pre-populated book (~100k resting orders).
//!   pipeline/*  – framing + decode + apply over a realistic synthetic message mix,
//!                 reported as throughput (elements = messages).

mod common;

use std::hint::black_box;

use criterion::{BatchSize, Criterion, Throughput, criterion_group, criterion_main};
use itch_reader::{
    book::BookManager, cursor::Cursor, protocol::Message, source::framing::read_message_block,
};

use common::*;

/// Byte offset of the first body field inside a *framed* message (2-byte len + 11-byte header).
const BODY: usize = 2 + 11;

fn bench_decode(c: &mut Criterion) {
    let mut g = c.benchmark_group("decode");
    g.throughput(Throughput::Elements(1));

    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("R_stock_directory", {
            let mut b = vec![];
            stock_directory(&mut b, 1);
            b
        }),
        ("A_add_order", {
            let mut b = vec![];
            add_order(&mut b, 1, 42, true, 100, 100_000);
            b
        }),
        ("F_add_order_mpid", {
            let mut b = vec![];
            add_order_mpid(&mut b, 1, 42, true, 100, 100_000);
            b
        }),
        ("E_order_executed", {
            let mut b = vec![];
            order_executed(&mut b, 1, 42, 100);
            b
        }),
        ("C_order_executed_price", {
            let mut b = vec![];
            order_executed_with_price(&mut b, 1, 42, 100, 100_000);
            b
        }),
        ("X_order_cancel", {
            let mut b = vec![];
            order_cancel(&mut b, 1, 42, 100);
            b
        }),
        ("D_order_delete", {
            let mut b = vec![];
            order_delete(&mut b, 1, 42);
            b
        }),
        ("U_order_replace", {
            let mut b = vec![];
            order_replace(&mut b, 1, 42, 43, 100, 100_000);
            b
        }),
        ("S_other_ignored", {
            let mut b = vec![];
            system_event(&mut b);
            b
        }),
    ];

    for (name, framed) in &cases {
        let msg = &framed[2..];
        g.bench_function(*name, |b| {
            b.iter(|| black_box(Message::decode(black_box(msg)).unwrap()))
        });
    }

    // Framing + decode, to see the cost of the length-prefix read.
    let framed = &cases[1].1;
    g.bench_function("A_add_order_with_framing", |b| {
        b.iter(|| {
            let mut cur = Cursor::new(black_box(framed));
            let block = read_message_block(&mut cur).unwrap();
            black_box(Message::decode(block).unwrap())
        })
    });

    g.finish();
}

/// A BookManager already holding a realistic number of resting orders and price levels.
fn populated_book() -> BookManager {
    let stream = synthetic_stream(50, 200_000, 50_000, 0xB00C);
    let mut book = BookManager::new();
    let mut cur = Cursor::new(&stream);
    while !cur.is_empty() {
        let block = read_message_block(&mut cur).unwrap();
        book.apply(Message::decode(block).unwrap()).unwrap();
    }
    book
}

#[inline]
fn apply(book: &mut BookManager, framed: &[u8]) {
    book.apply(Message::decode(&framed[2..]).unwrap()).unwrap();
}

#[inline]
fn set_u64(buf: &mut [u8], at: usize, v: u64) {
    buf[at..at + 8].copy_from_slice(&v.to_be_bytes());
}

fn bench_apply(c: &mut Criterion) {
    let mut g = c.benchmark_group("apply");
    let mut book = populated_book();
    eprintln!(
        "apply/*: pre-populated book has {} live orders, {} price levels",
        book.live_orders(),
        book.price_levels()
    );

    // Refs far above anything the synthetic stream uses, so there are no collisions.
    let mut next_ref: u64 = 1 << 40;
    const LOCATE: u16 = 7;
    let mid = 100_000 + LOCATE as u32 * 1_000;

    // Add + delete of the same order at an existing level: the most common pair in real feeds.
    {
        let mut add = vec![];
        add_order(&mut add, LOCATE, 0, true, 100, mid - 5);
        let mut del = vec![];
        order_delete(&mut del, LOCATE, 0);
        g.throughput(Throughput::Elements(2));
        g.bench_function("add_then_delete_existing_level", |b| {
            b.iter(|| {
                next_ref += 1;
                set_u64(&mut add, BODY, next_ref);
                set_u64(&mut del, BODY, next_ref);
                apply(&mut book, &add);
                apply(&mut book, &del);
            })
        });
    }

    // Add + delete at a brand-new price level: exercises BTreeMap insert/remove of a node.
    {
        let mut add = vec![];
        add_order(&mut add, LOCATE, 0, false, 100, mid + 50_000);
        let mut del = vec![];
        order_delete(&mut del, LOCATE, 0);
        g.throughput(Throughput::Elements(2));
        g.bench_function("add_then_delete_new_level", |b| {
            b.iter(|| {
                next_ref += 1;
                set_u64(&mut add, BODY, next_ref);
                set_u64(&mut del, BODY, next_ref);
                apply(&mut book, &add);
                apply(&mut book, &del);
            })
        });
    }

    // Replace chain: order N is replaced by N+1 each iteration (delete + add internally).
    {
        next_ref += 1;
        let mut seed = vec![];
        add_order(&mut seed, LOCATE, next_ref, true, 100, mid - 3);
        apply(&mut book, &seed);
        let mut rep = vec![];
        order_replace(&mut rep, LOCATE, 0, 0, 200, mid - 4);
        g.throughput(Throughput::Elements(1));
        g.bench_function("replace", |b| {
            b.iter(|| {
                set_u64(&mut rep, BODY, next_ref);
                set_u64(&mut rep, BODY + 8, next_ref + 1);
                next_ref += 1;
                apply(&mut book, &rep);
            })
        });
    }

    // Partial execution / cancel of one very large resting order (order stays live).
    // Each gets its own price level, far outside the synthetic range, so the level's
    // u32 share total can't overflow.
    for (i, (name, is_exec)) in [("execute_partial", true), ("cancel_partial", false)]
        .into_iter()
        .enumerate()
    {
        next_ref += 1;
        let oref = next_ref;
        let mut seed = vec![];
        add_order(&mut seed, LOCATE, oref, false, 4_000_000_000, mid + 10_000 + i as u32);
        apply(&mut book, &seed);
        let mut msg = vec![];
        if is_exec {
            order_executed(&mut msg, LOCATE, oref, 1);
        } else {
            order_cancel(&mut msg, LOCATE, oref, 1);
        }
        g.throughput(Throughput::Elements(1));
        g.bench_function(name, |b| b.iter(|| apply(&mut book, black_box(&msg))));
    }

    // Non-book message: the floor cost of the dispatch path.
    {
        let mut msg = vec![];
        system_event(&mut msg);
        g.throughput(Throughput::Elements(1));
        g.bench_function("other_ignored", |b| b.iter(|| apply(&mut book, black_box(&msg))));
    }

    g.finish();
}

fn bench_pipeline(c: &mut Criterion) {
    let mut g = c.benchmark_group("pipeline");
    g.sample_size(10);

    // Each iteration starts from a fresh BookManager. Its ~54 MiB of pre-reserved
    // capacity is only backed by physical pages on first touch, so the first-touch
    // page faults land inside the timed region. The short run is dominated by that
    // cold-start cost; the long run is closer to steady state.
    for &n in &[100_000usize, 1_000_000] {
        let n_stocks = 100u16;
        let stream = synthetic_stream(n_stocks, n, 50_000, 0x5EED);
        g.throughput(Throughput::Elements((n + n_stocks as usize) as u64));
        g.bench_function(format!("synthetic_mix_{n}"), |b| {
            b.iter_batched_ref(
                BookManager::new, // construction (~1M-slot hash map) is excluded from timing
                |book| {
                    let mut cur = Cursor::new(&stream);
                    while !cur.is_empty() {
                        let block = read_message_block(&mut cur).unwrap();
                        book.apply(Message::decode(block).unwrap()).unwrap();
                    }
                },
                BatchSize::LargeInput,
            )
        });
    }

    g.finish();
}

criterion_group!(benches, bench_decode, bench_apply, bench_pipeline);
criterion_main!(benches);
