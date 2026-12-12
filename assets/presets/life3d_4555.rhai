// Bays 3D Life 4555: survive with 4..=5 neighbors, birth with 5.
fn step(ctx) {
    let n = ctx.count_moore_nonzero();
    if ctx.state() == 1 {
        if n >= 4 && n <= 5 { 1 } else { 0 }
    } else {
        if n == 5 { 1 } else { 0 }
    }
}
