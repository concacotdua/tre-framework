#![no_std]

#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    loop {}
}

#[no_mangle]
pub extern "C" fn fib(n: i32) -> i32 {
    if n <= 1 {
        return n;
    }
    let (mut a, mut b) = (0, 1);
    let mut i = 2;
    while i <= n {
        let next = a + b;
        a = b;
        b = next;
        i += 1;
    }
    b
}

#[no_mangle]
pub extern "C" fn checksum(a: i32, b: i32) -> i32 {
    a.wrapping_mul(31).wrapping_add(b)
}
