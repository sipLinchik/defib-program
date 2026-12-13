fn main() {
    let mut svm = litesvm::LiteSVM::new();
    let id = solana_address::Address::from([7u8; 32]);
    let r = svm.add_program_from_file(id, std::env::args().nth(1).unwrap());
    println!("load v3 proxy: {:?}", r.map(|_| "ok"));
}
