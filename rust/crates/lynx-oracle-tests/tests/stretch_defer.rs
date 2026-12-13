//! Translation of `tests/StretchDefer190unTests.inc` (the queue's debounce, cancel and publish rules).
//! Skipped C++ cases: `stretch190un_build_keeps_the_instrument_while_the_stretch_renders` (needs
//! RackState internals) and `stretch190un_request_key` (`stretchRequestKey` / `stretchDeferrable` are not
//! part of the Rust API); `stretch190un_cancel_scope` is already covered by lynx-engine's unit tests.

use std::any::Any;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use lynx_engine::stretch_defer::{Answer, Queue, Result};

fn render_of(value: i32) -> impl Fn(&AtomicBool) -> Result + Send + Sync {
    move |_| Some(Arc::new(value))
}

fn result_of<T: Any + Send + Sync>(value: T) -> Result {
    Some(Arc::new(value))
}

#[test]
fn stretch190un_queue_debounces_a_drag() {
    let mut q = Queue::new(150.0);
    for k in 0..20 {
        // 20 steps, 50 ms apart
        let key = format!("bpm{}", 122 + k);
        assert_eq!(q.request(7, &key, Box::new(render_of(k)), 50.0 * k as f64), Answer::Deferred);
    }
    assert_eq!(q.waiting_count(), 1);
    let mut due = 0.0;
    assert!(q.next(950.0 + 149.0, Some(&mut due)).is_none()); // (the last step at 950 ms: due at 1100)
    assert!(due > 0.0 && due <= 1.0 + 1.0e-9);
    let job = q.next(1100.0, None).expect("the last step is due");
    assert_eq!(job.key, "bpm141");
    assert_eq!(job.channel, 7);
    assert_eq!((q.counts().started, q.is_running()), (1, true));
    assert!(q.next(5000.0, None).is_none()); // (one render at a time)
    // the same request again (another edit's build while it renders): nothing new waits, it stays deferred
    assert_eq!(q.request(7, "bpm141", Box::new(render_of(0)), 1200.0), Answer::Deferred);
    assert_eq!(q.waiting_count(), 0);
    let result = (job.render)(&job.cancelled);
    assert!(q.finished(&job, result));
    assert!(q.idle() && q.has_results());
    // the build that follows finds it ready; the publish lets it go
    let serial = q.begin_publish();
    assert_eq!(q.request(7, "bpm141", Box::new(render_of(0)), 1300.0), Answer::Ready);
    q.end_publish(serial);
    assert!(!q.has_results());
    let c = q.counts();
    assert_eq!((c.ready_hits, c.kept, c.cancelled), (1, 1, 0));
}

#[test]
fn stretch190un_queue_cancels_a_superseded_render() {
    let mut q = Queue::new(100.0);
    q.request(1, "a", Box::new(render_of(1)), 0.0);
    let first = q.next(100.0, None).expect("a is due");
    assert_eq!(first.key, "a");
    assert!(!first.cancelled.load(Ordering::Relaxed));
    assert_eq!(q.request(1, "b", Box::new(render_of(2)), 150.0), Answer::Deferred);
    assert!(first.cancelled.load(Ordering::Relaxed)); // (superseded: the stretch loops stop early)
    assert!(!q.finished(&first, result_of(1))); // (not kept)
    assert!(!q.has_results() && q.counts().cancelled == 1);
    assert!(q.next(200.0, None).is_none()); // (b waits for its own debounce: 150 + 100)
    let second = q.next(250.0, None).expect("b is due");
    assert_eq!(second.key, "b");
    assert!(q.finished(&second, result_of(2)));
    // a stale result of the channel goes when the channel asks for something else
    assert_eq!(q.request(1, "c", Box::new(render_of(3)), 400.0), Answer::Deferred);
    assert!(!q.has_results());
    // asking back for a key that is ready, after another channel's requests: still ready
    let third = q.next(500.0, None).expect("c is due");
    assert!(q.finished(&third, result_of(3)));
    assert_eq!(q.request(2, "x", Box::new(render_of(4)), 510.0), Answer::Deferred);
    assert_eq!(q.request(1, "c", Box::new(render_of(3)), 520.0), Answer::Ready);
    // a cancelled or failed render (None) is never kept
    let fourth = q.next(700.0, None).expect("x is due");
    assert_eq!(fourth.channel, 2);
    assert!(!q.finished(&fourth, None));
    // clear: the running render cancelled, everything waiting and every result dropped
    q.request(3, "y", Box::new(render_of(5)), 800.0);
    let fifth = q.next(900.0, None).expect("y is due");
    q.request(4, "z", Box::new(render_of(6)), 950.0);
    q.clear();
    assert!(fifth.cancelled.load(Ordering::Relaxed) && q.waiting_count() == 0 && !q.has_results());
}

#[test]
fn stretch190un_queue_keeps_results_across_publishes() {
    let mut q = Queue::new(0.0);
    q.request(1, "a", Box::new(render_of(1)), 0.0);
    q.request(2, "b", Box::new(render_of(2)), 0.0);
    let a = q.next(1.0, None).expect("a is due");
    assert!(q.finished(&a, result_of(1)));
    let publish = q.begin_publish();
    let b = q.next(2.0, None).expect("b is due"); // (finishes during the publish)
    assert!(q.finished(&b, result_of(2)));
    q.end_publish(publish);
    assert_eq!(q.request(1, "a", Box::new(render_of(1)), 3.0), Answer::Deferred); // (a went: asked again)
    assert_eq!(q.request(2, "b", Box::new(render_of(2)), 3.0), Answer::Ready); // (b stays for the next build)
}
