#[tokio::main]
async fn main() {
    let addr = std::env::var("PROSA_ADDR").unwrap_or_else(|_| "0.0.0.0:7700".into());
    let db = std::env::var("PROSA_DB").unwrap_or_else(|_| "prosa.db".into());
    let listener = match tokio::net::TcpListener::bind(&addr).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("Não consegui abrir {addr}: {e}");
            std::process::exit(1);
        }
    };
    println!("Prosa ouvindo em {addr} (banco: {db})");
    if let Err(e) = prosa_server::serve(listener, &db).await {
        eprintln!("Erro: {e}");
        std::process::exit(1);
    }
}
