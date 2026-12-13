//! The message thread's lifecycle over the real pipe: the worker loop runs in a thread, the parent sends
//! C++-framed `ValueTree` messages, gets the replies, and the loop ends when the pipe closes or a `quit`
//! arrives. (The worker itself is `lynx-bridge-b`'s `worker`; the pipe is `pipe`.)

use lynx_bridge_b::pipe::PipeChannel;
use lynx_bridge_b::wire::Tree;
use lynx_bridge_b::worker::{Control, WorkerExit, run_worker};

/// The dispatch of a fake sandbox worker: answers every message but `quit` with a `reply` child tree.
fn dispatch(message: Tree, outgoing: &mut Vec<Tree>) -> Control {
    match message.kind.as_str() {
        "quit" => Control::Quit,
        "crash" => Control::Crash,
        _ => {
            let mut reply = Tree::new("reply").with("to", message.kind.clone());
            if let Some(seq) = message.get("seq") {
                reply.set("seq", seq.clone());
            }
            outgoing.push(reply);
            Control::Continue
        }
    }
}

#[test]
fn the_worker_thread_answers_until_the_parent_closes_the_pipe() {
    let (mut parent, child) = PipeChannel::pair().unwrap();
    let thread = std::thread::spawn(move || {
        let mut channel = child;
        run_worker(&mut channel, &(), dispatch)
    });

    // the parent side speaks the C++ stream: a JUCE ValueTree in JUCE's InterprocessConnection frame
    assert!(parent.send_message(&Tree::new("open").with("seq", 7i32).encode()));
    let reply = Tree::decode(&parent.receive_timeout(1000).unwrap()).unwrap();
    assert_eq!(reply.kind, "reply");
    assert_eq!(reply.get_str("to"), Some("open"));
    assert_eq!(reply.get_int("seq"), Some(7));

    // several messages are framed apart
    for kind in ["getState", "setState"] {
        parent.send_message(&Tree::new(kind).encode());
        let reply = Tree::decode(&parent.receive_timeout(1000).unwrap()).unwrap();
        assert_eq!(reply.get_str("to"), Some(kind));
    }

    // the parent end goes: the worker sees the connection lost and the thread ends
    drop(parent);
    assert_eq!(thread.join().unwrap(), WorkerExit::ConnectionLost);
}

#[test]
fn a_quit_message_ends_the_worker_thread() {
    let (mut parent, child) = PipeChannel::pair().unwrap();
    let thread = std::thread::spawn(move || {
        let mut channel = child;
        run_worker(&mut channel, &(), dispatch)
    });
    parent.send_message(&Tree::new("quit").encode());
    assert_eq!(thread.join().unwrap(), WorkerExit::Shutdown);
    // the child dropped its end
    assert_eq!(parent.receive_timeout(1000), None);
}

#[test]
fn a_crash_message_ends_the_worker_thread_as_a_crash() {
    let (mut parent, child) = PipeChannel::pair().unwrap();
    let thread = std::thread::spawn(move || {
        let mut channel = child;
        run_worker(&mut channel, &(), dispatch)
    });
    parent.send_message(&Tree::new("crash").encode());
    assert_eq!(thread.join().unwrap(), WorkerExit::Crash);
}

#[test]
fn an_undecodable_message_is_dropped_and_the_thread_keeps_going() {
    let (mut parent, child) = PipeChannel::pair().unwrap();
    let thread = std::thread::spawn(move || {
        let mut channel = child;
        run_worker(&mut channel, &(), dispatch)
    });
    // a valid JUCE frame whose payload is not a tree (an empty type name)
    assert!(parent.send_message(&[0, 0, 0]));
    parent.send_message(&Tree::new("after").encode());
    let reply = Tree::decode(&parent.receive_timeout(1000).unwrap()).unwrap();
    assert_eq!(reply.get_str("to"), Some("after"));
    drop(parent);
    assert_eq!(thread.join().unwrap(), WorkerExit::ConnectionLost);
}
