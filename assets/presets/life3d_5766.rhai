// Bays 3D Life 5766: survive with 5..=7 neighbors, birth with 6.
fn step(ctx) {
    let n = ctx.count_moore_nonzero();
    if ctx.state() == 1 {
        if n >= 5 && n <= 7 { 1 } else { 0 }
    } else {
        if n == 6 { 1 } else { 0 }
    }
}
