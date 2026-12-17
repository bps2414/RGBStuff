// One thread per output cell. Keep the read budget independent of desktop resolution.
Texture2D<float4> desktop : register(t0);
RWTexture2D<unorm float4> reduced : register(u0);

[numthreads(8, 4, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint w, h, cols, rows;
    desktop.GetDimensions(w, h);
    reduced.GetDimensions(cols, rows);
    float2 cell = float2(w, h) / float2(cols, rows);
    float3 rgb = 0;
    [unroll] for (uint y = 0; y < 6; ++y) {
        [unroll] for (uint x = 0; x < 6; ++x) {
            uint2 xy = (id.xy + (float2(x, y) + 0.5) / 6.0) * cell;
            rgb += desktop.Load(int3(xy, 0)).rgb;
        }
    }
    // CPU fallback and GPU path both return BGRA bytes.
    reduced[id.xy] = float4(rgb.bgr / 36.0, 1);
}
