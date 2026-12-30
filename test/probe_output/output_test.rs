// SAFETY(unsafe_code): Only this Mac test calls the three argument-free C++ routines, once on the main thread.
unsafe extern "C" {
    safe fn beginTest();
    safe fn dataStop();
    safe fn abortTest();
}

fn main() {
    let mode = std::env::args().nth(1).unwrap();
    beginTest();
    println!("from Rust");
    match mode.as_str() {
        "return" => (),
        "exit" => std::process::exit(86),
        "panic" => panic!("output test"),
        "abort" => abortTest(),
        "stop" => dataStop(),
        "signal" => {
            eprintln!("ready");
            std::thread::park();
        }
        _ => unreachable!(),
    }
}
