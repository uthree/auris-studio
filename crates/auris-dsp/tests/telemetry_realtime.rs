//! Watching an effect must allocate nothing on the audio thread, whatever is being turned.

use auris_core::registry::PluginRegistry;
use auris_core::{AudioBuffer, Effect, PrepareContext, ProcessContext};
use auris_dsp::DspPack;
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

thread_local! {
    static WATCHING: Cell<bool> = const { Cell::new(false) };
    static COUNT: Cell<usize> = const { Cell::new(0) };
}

struct Allocator;

fn record() {
    if WATCHING.try_with(Cell::get).unwrap_or(false) {
        let _ = COUNT.try_with(|count| count.set(count.get() + 1));
    }
}

// SAFETY: storage operations forward unchanged to System; const thread locals allocate
// nothing, and try_with handles teardown without panicking inside the allocator.
unsafe impl GlobalAlloc for Allocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record();
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // A free is as unwelcome in a callback as the allocation it pairs with.
        record();
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        record();
        unsafe { System.realloc(ptr, layout, size) }
    }
}

#[global_allocator]
static ALLOCATOR: Allocator = Allocator;

const RATE: f64 = 48_000.0;
const FRAMES: usize = 256;

/// Runs `work` as the audio thread would, and answers how often it went to the allocator.
fn allocations(work: impl FnOnce()) -> usize {
    COUNT.with(|count| count.set(0));
    WATCHING.with(|watching| watching.set(true));
    work();
    WATCHING.with(|watching| watching.set(false));
    COUNT.with(Cell::get)
}

/// Two seconds of a tone with every parameter swept across its range as it plays.
fn play(effect: &mut dyn Effect, key: Option<&AudioBuffer>) -> usize {
    let ranges: Vec<_> = effect
        .parameters()
        .iter()
        .map(|parameter| (parameter.id, parameter.min, parameter.max))
        .collect();
    let blocks = 2 * RATE as usize / FRAMES;
    let mut buffer = AudioBuffer::stereo(FRAMES, RATE);
    allocations(|| {
        for block in 0..blocks {
            let along = block as f32 / blocks as f32;
            for (id, min, max) in &ranges {
                effect.set_param(*id, min + (max - min) * along);
            }
            for channel in buffer.channels_mut() {
                for (n, sample) in channel.iter_mut().enumerate() {
                    *sample = ((block * FRAMES + n) as f32 * 0.05).sin() * 0.5;
                }
            }
            let start = (block * FRAMES) as u64;
            let ctx = ProcessContext::realtime(RATE, FRAMES, start, 120.0, true);
            match key {
                Some(key) => effect.process_with_sidechain(&mut buffer, key, &ctx),
                None => effect.process(&mut buffer, &ctx),
            }
        }
        effect.reset();
    })
}

#[test]
fn an_allocation_would_be_noticed() {
    let taken = allocations(|| drop(std::hint::black_box(Vec::<u8>::with_capacity(64))));
    assert_eq!(taken, 2);
}

#[test]
fn watching_any_effect_allocates_nothing() {
    let mut registry = PluginRegistry::new();
    registry.install::<DspPack>();
    let ids: Vec<String> = registry
        .effects()
        .map(|descriptor| descriptor.id.to_string())
        .collect();
    let mut seen = 0;
    for id in ids {
        let mut effect = registry.create_effect(&id).unwrap();
        effect.prepare(&PrepareContext::new(RATE, FRAMES, 2));
        let Some(monitor) = effect.resonance_monitor() else {
            continue;
        };
        monitor.watch(true);
        assert_eq!(play(effect.as_mut(), None), 0, "{id}");
        let published = monitor.published();
        assert!(
            (50..=62).contains(&published),
            "{id} published {published} frames in two seconds"
        );
        seen += 1;
    }
    assert_eq!(seen, 16, "every effect but the equaliser");
}

#[test]
fn watching_a_keyed_compressor_allocates_nothing() {
    let mut registry = PluginRegistry::new();
    registry.install::<DspPack>();
    let mut effect = registry.create_effect("auris.fx.compressor").unwrap();
    effect.prepare(&PrepareContext::new(RATE, FRAMES, 2));
    let monitor = effect.resonance_monitor().unwrap();
    monitor.watch(true);
    let key = AudioBuffer::from_planar(vec![vec![0.9; FRAMES]; 2], RATE).unwrap();
    assert_eq!(play(effect.as_mut(), Some(&key)), 0);
    let frame = monitor.read().unwrap();
    assert_eq!(frame.values[7], 1.0, "it said what it was listening to");
}
