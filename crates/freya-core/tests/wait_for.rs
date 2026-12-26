use std::{
    future::Future,
    pin::pin,
    sync::{
        Arc,
        atomic::{
            AtomicUsize,
            Ordering,
        },
    },
    task::{
        Context,
        Poll,
        Wake,
        Waker,
    },
};

use freya_core::{
    prelude::*,
    runner::Runner,
};

#[derive(Default)]
struct WakeCount(AtomicUsize);

impl Wake for WakeCount {
    fn wake(self: Arc<Self>) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}

#[test]
fn wait_for_checks_the_current_value() {
    let runner = Runner::new(|| rect().into_element());
    let state = runner.run_in(|| State::create(true));
    let mut waiting = pin!(ReactiveContext::wait_for(|| *state.read()));
    let mut context = Context::from_waker(Waker::noop());

    assert_eq!(waiting.as_mut().poll(&mut context), Poll::Ready(()));
}

#[test]
fn wait_for_wakes_and_rechecks_until_matched() {
    let runner = Runner::new(|| rect().into_element());
    let mut state = runner.run_in(|| State::create(0));
    let readable = Readable::from_state(state);
    let mut waiting = pin!(ReactiveContext::wait_for(|| *readable.read() >= 2));
    let wakes = Arc::new(WakeCount::default());
    let waker = Waker::from(wakes.clone());
    let mut context = Context::from_waker(&waker);

    assert_eq!(waiting.as_mut().poll(&mut context), Poll::Pending);
    state.set(1);
    assert_eq!(wakes.0.load(Ordering::Relaxed), 1);
    assert_eq!(waiting.as_mut().poll(&mut context), Poll::Pending);
    state.set(2);
    assert_eq!(wakes.0.load(Ordering::Relaxed), 2);
    assert_eq!(waiting.as_mut().poll(&mut context), Poll::Ready(()));
}

#[test]
fn dropping_wait_for_stops_notifications() {
    let runner = Runner::new(|| rect().into_element());
    let mut state = runner.run_in(|| State::create(false));
    let wakes = Arc::new(WakeCount::default());
    let waker = Waker::from(wakes.clone());
    let mut context = Context::from_waker(&waker);

    {
        let mut waiting = pin!(ReactiveContext::wait_for(|| *state.read()));
        assert_eq!(waiting.as_mut().poll(&mut context), Poll::Pending);
    }

    state.set(true);
    assert_eq!(wakes.0.load(Ordering::Relaxed), 0);
}
