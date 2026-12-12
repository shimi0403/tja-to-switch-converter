use cli::args::parse_args_from;
use cli::pipeline;

fn main() {
    std::process::exit(real_main());
}

fn real_main() -> i32 {
    let args = match parse_args_from(std::env::args_os()) {
        Ok(args) => args,
        Err(err) => err.exit(),
    };
    match pipeline::run(&args) {
        Ok(_summary) => 0,
        Err(err) => {
            eprintln!("Error: {err}");
            1
        }
    }
}
