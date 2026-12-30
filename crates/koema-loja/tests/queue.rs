//! The Fila by itself, with orders made up by the test.

use std::{cell::RefCell, rc::Rc};

use koema_loja::queue::{End, Handle, Origin, Queue, Spec, State};

/// The thread of a build says how far it is through the main loop: what it said last can come after the order ended.
#[test]
fn what_the_work_says_after_the_order_ended_does_not_bring_it_back() {
    let queue = Queue::default();
    let kept = Rc::new(RefCell::new(None::<Handle>));
    let keep = kept.clone();
    let task = queue.add(Spec {
        title: "x".to_owned(),
        icon: Default::default(),
        source: "x".to_owned(),
        key: "x".to_owned(),
        removing: false,
        from: Origin::Repository,
        run: Box::new(move |handle| {
            *keep.borrow_mut() = Some(handle);
            Box::pin(async { End::Cancelled })
        }),
    });
    let context = glib::MainContext::default();
    while task.state().active() {
        context.iteration(true);
    }
    kept.borrow().as_ref().unwrap().running(None, Some("late".to_owned()), true);
    assert_eq!((task.state(), queue.active()), (State::Cancelled, 0));
}
