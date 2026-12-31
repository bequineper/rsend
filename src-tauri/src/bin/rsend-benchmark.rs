fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() != 4 {
        eprintln!("usage: rsend-benchmark ROOT SANDBOX VARIANT upload|download");
        std::process::exit(2);
    }
    let upload = match args[3].as_str() {
        "upload" => true,
        "download" => false,
        _ => {
            eprintln!("invalid direction");
            std::process::exit(2);
        }
    };
    match rsend_lib::live::benchmark_transfer(args[0].clone().into(), &args[1], &args[2], upload) {
        Ok(summary) => println!("{summary}"),
        Err(_) => {
            eprintln!("benchmark transfer failed");
            std::process::exit(1);
        }
    }
}
