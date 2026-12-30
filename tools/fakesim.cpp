// A pretend Flight Simulator for testing: draws about 60 frames a second and stutters on purpose.
// Run as "fakesim <seconds>". Every 20 seconds one frame takes 250 ms, and every second time
// NoisyUpdater.exe, a copy of this same program, hogs a processor core as well ("busy <ms>").
#include <windows.h>
#include <d3d11.h>
#include <cstdio>
#include <cstdlib>
#include <cstring>

static double now() {
    LARGE_INTEGER f, c;
    QueryPerformanceFrequency(&f);
    QueryPerformanceCounter(&c);
    return c.QuadPart * 1000.0 / f.QuadPart;
}
static void spin(double ms) { for (double end = now() + ms; now() < end;) {} }

int main(int argc, char** argv) {
    if (argc > 2 && !strcmp(argv[1], "busy")) { spin(atof(argv[2])); return 0; }
    double seconds = argc > 1 ? atof(argv[1]) : 60;

    WNDCLASSA wc = {};
    wc.lpfnWndProc = DefWindowProcA;
    wc.lpszClassName = "fakesim";
    RegisterClassA(&wc);
    HWND window = CreateWindowA("fakesim", "Pretend sim", WS_OVERLAPPEDWINDOW | WS_VISIBLE, 50, 50, 640, 360, 0, 0, 0, 0);

    DXGI_SWAP_CHAIN_DESC d = {};
    d.BufferCount = 2;
    d.BufferDesc.Format = DXGI_FORMAT_R8G8B8A8_UNORM;
    d.BufferUsage = DXGI_USAGE_RENDER_TARGET_OUTPUT;
    d.OutputWindow = window;
    d.SampleDesc.Count = 1;
    d.Windowed = TRUE;
    d.SwapEffect = DXGI_SWAP_EFFECT_FLIP_DISCARD;
    IDXGISwapChain* chain; ID3D11Device* device; ID3D11DeviceContext* context;
    if (FAILED(D3D11CreateDeviceAndSwapChain(0, D3D_DRIVER_TYPE_WARP, 0, 0, 0, 0, D3D11_SDK_VERSION, &d, &chain, &device, 0, &context))) { puts("no graphics"); return 1; }
    ID3D11Texture2D* back; ID3D11RenderTargetView* view;
    chain->GetBuffer(0, __uuidof(ID3D11Texture2D), (void**)&back);
    device->CreateRenderTargetView(back, 0, &view);

    double start = now(), next = 20000;
    int frames = 0;
    for (int stutters = 0; now() - start < seconds * 1000;) {
        MSG m;
        while (PeekMessageA(&m, 0, 0, 0, PM_REMOVE)) DispatchMessageA(&m);
        double t = now() - start;
        if (t > next) {
            next += 20000;
            if (++stutters % 2 == 0) {
                STARTUPINFOA si = {sizeof si}; PROCESS_INFORMATION pi;
                char line[] = "NoisyUpdater.exe busy 1500";
                if (!CreateProcessA(0, line, 0, 0, 0, 0, 0, 0, &si, &pi)) puts("no NoisyUpdater");
            }
            spin(250);
        }
        float colour[4] = {0.2f, 0.4f, (float)((int)t % 1000) / 1000, 1};
        context->OMSetRenderTargets(1, &view, 0);
        context->ClearRenderTargetView(view, colour);
        chain->Present(0, 0);
        frames++;
        Sleep(15);
    }
    printf("%d frames\n", frames);
}
