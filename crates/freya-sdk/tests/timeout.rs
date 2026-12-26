use std::{
    cell::Cell,
    rc::Rc,
    thread,
    time::{
        Duration,
        Instant,
    },
};

use freya_core::{
    prelude::*,
    runner::{
        Runner,
        TasksPollStage,
    },
};
use freya_sdk::timeout::use_timeout;

#[test]
fn expired_timeout_stays_idle_until_reset() {
    let duration = Duration::from_millis(20);
    let timeout = Rc::new(Cell::new(None));
    let mut runner = Runner::new({
        let timeout = timeout.clone();
        move || {
            timeout.set(Some(use_timeout(|| duration)));
            rect().into_element()
        }
    });
    runner.sync_and_update();
    let mut timeout = timeout.get().unwrap();

    for _ in 0..2 {
        let deadline = Instant::now() + Duration::from_secs(2);
        while !runner.run_in(|| timeout.elapsed()) {
            assert!(Instant::now() < deadline, "timeout did not elapse");
            runner.handle_events_immediately();
            thread::sleep(Duration::from_millis(1));
        }

        let deadline = Instant::now() + duration * 3;
        while Instant::now() < deadline {
            runner.handle_events_immediately_with(&mut |stage| {
                assert_ne!(
                    stage,
                    TasksPollStage::Started,
                    "expired timeout woke the runner"
                );
            });
            thread::sleep(Duration::from_millis(1));
        }

        runner.run_in(|| {
            timeout.reset();
            assert!(!timeout.elapsed());
        });
    }
}
