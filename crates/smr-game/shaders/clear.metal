// A Metal attachment load action clears the entire atlas. A clipped triangle
// instead resets just the recycled shadow tile, including depth at the far plane.
vertex float4 vertexShader(uint id [[vertex_id]]) {
    return float4(id == 1 ? 3 : -1, id == 2 ? 3 : -1, 1, 1);
}
fragment float4 fragmentShader() { return float4(0); }
