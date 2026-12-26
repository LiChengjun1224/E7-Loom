// 每层对应一个图标和尺度。只计算整数点积，积分图、NCC、排序与精搜共用 CPU 路径。
Texture2D<uint> atlas : register(t0);
RWTexture2D<uint> scores : register(u0);

uint3 rgb(uint pixel) {
    return uint3(pixel, pixel >> 8, pixel >> 16) & 255u;
}

[numthreads(8, 8, 1)]
void main(uint3 pos : SV_DispatchThreadID) {
    uint w = atlas[uint2(0, 0)], h = atlas[uint2(1, 0)];
    uint base = atlas[uint2(2 + pos.z, 0)];
    uint tw = atlas[uint2(0, base)], th = atlas[uint2(1, base)];
    if (pos.x >= w || pos.y >= h) return;
    uint sum = 0;
    if (pos.x + tw <= w && pos.y + th <= h) {
        for (uint y = 0; y < th; ++y) {
            for (uint x = 0; x < tw; ++x) {
                uint3 a = rgb(atlas[pos.xy + uint2(x, y + 1)]);
                uint3 b = rgb(atlas[uint2(x, base + 1 + y)]);
                sum += a.r*b.r + a.g*b.g + a.b*b.b;
            }
        }
    }
    scores[uint2(pos.x, pos.y + pos.z*h)] = sum;
}
