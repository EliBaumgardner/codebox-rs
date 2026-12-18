mod consts;
mod math;
mod network;

fn helper() -> u32 {
    math::compute(3)
}

fn main() {
    println!("{}", helper());
}
