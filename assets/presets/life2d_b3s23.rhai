// Conway's Game of Life (B3/S23), planar. Use the 2D counters on D=1 grids:
// the 26-neighborhood would wrap z onto the same layer and over-count.
fn step(ctx) {
    let n = ctx.count_moore_2d_nonzero();
    if ctx.state() == 1 {
        if n == 2 || n == 3 { 1 } else { 0 }
    } else {
        if n == 3 { 1 } else { 0 }
    }
}
