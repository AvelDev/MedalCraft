// Mixes pictures in linear light and turns the result into what the encoder takes.
Texture2D<float4> picture : register(t0);
SamplerState smooth : register(s0);

cbuffer About : register(b0) {
    float4 source;  // left, top, width and height of the taken part
    float weight;
    float white;    // what makes the white of SDR 1.0, for pictures of a monitor in HDR
    float is_linear;
    float is_hdr;   // the result keeps HDR
};

struct Corner {
    float4 place : SV_Position;
    float2 at : TEXCOORD0;
};

Corner whole(uint id : SV_VertexID) {
    Corner c;
    float2 at = float2((id << 1) & 2, id & 2);
    c.place = float4(at.x * 2 - 1, 1 - at.y * 2, 0, 1);
    c.at = source.xy + at * source.zw;
    return c;
}

float3 to_linear(float3 c) {
    return c <= 0.04045 ? c / 12.92 : pow(abs(c + 0.055) / 1.055, 2.4);
}

float3 to_srgb(float3 c) {
    return c <= 0.0031308 ? c * 12.92 : 1.055 * pow(abs(c), 1 / 2.4) - 0.055;
}

float3 look(float2 at) {
    float3 c = picture.Sample(smooth, at).rgb;
    return is_linear > 0 ? c : to_linear(c);
}

float4 add(Corner c) : SV_Target {
    // Four places of a pixel: one would leave out some when the picture gets smaller.
    float2 x = ddx(c.at) * 0.25, y = ddy(c.at) * 0.25;
    float3 sum = look(c.at - x - y) + look(c.at + x - y) + look(c.at - x + y) + look(c.at + x + y);
    return float4(sum * 0.25 * weight, weight);
}

// The white of SDR stays almost white, and brighter light bends towards it.
float3 fit(float3 c) {
    const float knee = 0.9;
    c = max(c * white, 0);
    float most = max(max(c.r, c.g), c.b);
    if (most <= knee) return c;
    float bent = knee + (1 - knee) * (1 - exp(-(most - knee) / (1 - knee)));
    return c * (bent / most);
}

float3 pq(float3 nits) {
    const float m1 = 0.1593017578125, m2 = 78.84375, c1 = 0.8359375, c2 = 18.8515625, c3 = 18.6875;
    float3 p = pow(saturate(nits / 10000), m1);
    return pow((c1 + c2 * p) / (1 + c3 * p), m2);
}

float3 encoded(int2 at) {
    float4 mixed = picture.Load(int3(at, 0));
    // Nothing was drawn next to a window of another shape.
    float3 c = mixed.a > 0 ? mixed.rgb / mixed.a : 0;
    if (is_hdr > 0) {
        const float3x3 wide = {
            0.627404, 0.329283, 0.043313,
            0.069097, 0.919540, 0.011362,
            0.016391, 0.088013, 0.895595,
        };
        return pq(max(mul(wide, c * 80), 0));
    }
    return saturate(to_srgb(is_linear > 0 ? fit(c) : saturate(c)));
}

float luma(float3 c) {
    return dot(c, is_hdr > 0 ? float3(0.2627, 0.6780, 0.0593) : float3(0.2126, 0.7152, 0.0722));
}

float4 colours(Corner c) : SV_Target {
    return float4(encoded(int2(c.place.xy)), 1);
}

// P010 keeps its 10 bits at the top of 16.
float code(float value) {
    return is_hdr > 0 ? round(value * 4) * 64 / 65535 : value / 255;
}

float4 light(Corner c) : SV_Target {
    return code(16 + 219 * luma(encoded(int2(c.place.xy))));
}

float4 chroma(Corner c) : SV_Target {
    int2 at = int2(c.place.xy) * 2;
    float3 mean = (encoded(at) + encoded(at + int2(1, 0)) + encoded(at + int2(0, 1))
        + encoded(at + int2(1, 1))) / 4;
    float2 span = is_hdr > 0 ? float2(1.8814, 1.4746) : float2(1.8556, 1.5748);
    float2 uv = 128 + 224 * (mean.br - luma(mean)) / span;
    return float4(code(uv.x), code(uv.y), 0, 1);
}
