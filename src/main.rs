use std::process;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    process::exit(mkfilelist::run(&args_refs));
}

