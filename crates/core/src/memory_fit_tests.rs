//! What is kept to draw quicker keeps within what the device has free: a big project opened on a
//! phone with 3.6 GB of memory and 945 MB of it free asked the GPU and the processor for some
//! 1.6 GB together, and the system ended the app.

use crate::MemoryFacts;

const MB: u64 = 1 << 20;

/// The device a big project was opened on: its memory, what was free as it opened, the app's share.
fn phone() -> MemoryFacts {
    MemoryFacts { total: Some(3642 * MB), available: Some(945 * MB), app: Some(512 * MB) }
}

/// All the budgets as the session hands them out.
fn handed_out(m: &MemoryFacts) -> u64 {
    let gpu = m.gpu_budgets();
    gpu.layers + gpu.composite + gpu.nested + m.gpu_frames_budget() + m.processor_frames_budget() + m.pictures_budget()
}

#[test]
fn a_big_projects_budgets_keep_within_half_of_what_is_free() {
    let m = phone();
    // as made from the whole memory they are far more than is free
    assert!(m.whole_budgets_sum() > 945 * MB, "{} MB", m.whole_budgets_sum() / MB);
    let all = handed_out(&m);
    assert!(all <= 945 * MB / 2, "the budgets take {} MB of 945 MB free", all / MB);
    // and still enough to draw a 1920×1080 frame's layers and its composite
    let gpu = m.gpu_budgets();
    assert!(gpu.layers >= 100 * MB && gpu.composite >= 32 * MB, "{gpu:?}");
    assert!(gpu.unshown <= gpu.layers / 4);
}

#[test]
fn a_device_with_room_keeps_its_budgets_whole() {
    let roomy = MemoryFacts { total: Some(12 << 30), available: Some(11 << 30), app: Some(512 * MB) };
    assert_eq!(roomy.gpu_budgets(), tooncraft_gpu::budgets_for(roomy.total, roomy.available));
    assert_eq!(handed_out(&roomy), roomy.whole_budgets_sum());
    // nothing said of what is free: nothing cut
    let unknown = MemoryFacts { total: Some(3642 * MB), available: None, app: None };
    assert_eq!(handed_out(&unknown), unknown.whole_budgets_sum());
}

#[test]
fn less_free_memory_cuts_every_budget_alike() {
    let less = MemoryFacts { available: Some(400 * MB), ..phone() };
    let more = phone();
    assert!(handed_out(&less) <= 200 * MB);
    assert!(less.gpu_budgets().layers < more.gpu_budgets().layers);
    assert!(less.pictures_budget() < more.pictures_budget());
    assert!(less.processor_frames_budget() < more.processor_frames_budget());
}
