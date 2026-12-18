use spritzer::boundary::cli::sql_client;

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::ExitCode::from(sql_client::run(&args) as u8)
}
