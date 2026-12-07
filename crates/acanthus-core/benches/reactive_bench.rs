use std::hint::black_box;
use std::time::Instant;

use acanthus_core::{Memo, Scope, Signal, batch};

fn measure(name: &str, iters: usize, mut f: impl FnMut()) {
    for _ in 0..50 {
        f();
    }
    let mut samples_ns = Vec::with_capacity(iters);
    for _ in 0..iters {
        let start = Instant::now();
        f();
        samples_ns.push(start.elapsed().as_nanos() as u64);
    }
    samples_ns.sort_unstable();
    let p50 = samples_ns[samples_ns.len() / 2] as f64 / 1000.0;
    let p95 = samples_ns[(samples_ns.len() * 95) / 100] as f64 / 1000.0;
    let p99 = samples_ns[(samples_ns.len() * 99) / 100] as f64 / 1000.0;
    println!("{name:<32} p50={p50:8.2} us  p95={p95:8.2} us  p99={p99:8.2} us  (n={iters})");
}

fn main() {
    let sig = Signal::new(0i32);
    let mut n = 0i32;
    measure("signal_set_unobserved", 2_000, || {
        n = n.wrapping_add(1);
        sig.set(black_box(n));
    });

    let static_sig = Signal::constant(42i32);
    measure("signal_constant_get", 2_000, || {
        black_box(static_sig.get());
    });

    let src = Signal::new(1i32);
    let s1 = src.clone();
    let (l, _left_fx) = Memo::new(move || s1.get().wrapping_mul(3)).split();
    let s2 = src.clone();
    let (r, _right_fx) = Memo::new(move || s2.get().wrapping_add(7)).split();
    let join = Memo::new(move || l.get().wrapping_add(r.get()));
    let mut k = 0i32;
    measure("memo_diamond_propagate", 2_000, || {
        k = k.wrapping_add(1);
        src.set(black_box(k));
        black_box(join.get());
    });

    let fan_src = Signal::new(0i32);
    let mut scope = Scope::default();
    let sink = std::rc::Rc::new(std::cell::Cell::new(0i32));
    for _ in 0..200 {
        let s = fan_src.clone();
        let out = sink.clone();
        scope.effect(move || {
            out.set(out.get().wrapping_add(s.get()));
        });
    }
    let mut m = 0i32;
    measure("fanout_200_effects_batch", 500, || {
        m = m.wrapping_add(1);
        batch(|| {
            fan_src.set(black_box(m));
        });
    });
    drop(scope);
}
