fn main() {
    let values: Vec<u32> = (0..32).map(|x| x * 2).collect();
    assert_eq!(values.iter().sum::<u32>(), 992);
    println!("rust-riscv64-offline-ok");
}
