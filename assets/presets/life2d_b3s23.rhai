// Conway's Game of Life (B3/S23)
fn step(ctx) {
    let n = ctx.count_moore_nonzero();
    if ctx.state() == 1 {
        if n == 2 || n == 3 { 1 } else { 0 }
    } else {
        if n == 3 { 1 } else { 0 }
    }
}
