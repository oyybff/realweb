#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <timeapi.h>
#include <atomic>
#include <string>
#include <thread>
#include <mutex>
#include <cstdio>
#include <cstring>
#include "main.h"

namespace {
constexpr wchar_t kPipe[] = L"\\\\.\\pipe\\PhoneKitNativeInput";
constexpr uint32_t kBlock = VH_BLOCK_KEYBOARD | VH_BLOCK_MOUSE | VH_BLOCK_MOUSE_POINTER;
// Every pad button/stick/trigger except START. Under VODKA's keyboard-and-mouse layer the
// physical mouse is also fed to the game as a virtual pad (right stick = look, Mouse1 = RT),
// which ViceHook's keyboard/mouse block does not cover. Holding these keeps the camera and
// the character still while the phone web page has the input.
constexpr uint32_t kPadMask = 0x0001u|0x0002u|0x0004u|0x0008u|0x0020u|0x0040u|0x0080u|
                              0x0100u|0x0200u|0x1000u|0x2000u|0x4000u|0x8000u|
                              VH_PADMASK_LT|VH_PADMASK_RT|VH_PADMASK_LEFT_STICK|VH_PADMASK_RIGHT_STICK;
HMODULE g_module{};
std::atomic_bool g_armed{false};
std::atomic_bool g_mode{false};
// VK_DOWN only raises this; the toggle itself runs on the script thread. Calling
// inputOwnerPush/Pop straight from the ViceHook keyboard callback can deadlock
// ViceHook's own input lock (the game then stops making frames).
std::atomic_bool g_toggle_request{false};
std::atomic_bool g_running{true};
std::atomic_bool g_pipeReady{false};
HANDLE g_pipe=INVALID_HANDLE_VALUE;
std::mutex g_writeMutex;
std::mutex g_modeMutex;
int g_owner=0;
uint32_t g_lastButtons=0;
bool g_lastInside=false;
int32_t g_lastWheel=0, g_lastX=-1, g_lastY=-1;
// Virtual cursor in the 345x603 page, kept 0..65535. ViceHook's pointer-hold mode reports
// x/y relative to the window centre (or a pinned absolute cursor); either way we integrate
// frame-to-frame deltas so the pointer starts at the page centre and behaves like a mouse.
bool g_haveMouse=false;
float g_lastMx=0.5f, g_lastMy=0.5f, g_vcx=0.5f, g_vcy=0.5f;
// VhMouse x/y are normalized independently to the game window's width/height, while the
// virtual cursor is normalized to the phone page's CSS size (345x603). Without correcting
// for that, equal physical mouse motion moves the phone cursor further vertically than
// horizontally. gainY = gainX * (phone_w * win_h) / (phone_h * win_w) makes CSS px per
// mouse count identical on both axes.
float g_gainYRatio=0.3218f;
float computeGainYRatio() {
    HWND hwnd=GetForegroundWindow();
    RECT rc{};
    if(hwnd && GetClientRect(hwnd,&rc)) {
        float ww=(float)(rc.right-rc.left), wh=(float)(rc.bottom-rc.top);
        if(ww>1.0f && wh>1.0f) return (wh/ww)*(345.0f/603.0f);
    }
    return (1440.0f/2560.0f)*(345.0f/603.0f);
}
int g_outsideFrames=0;
std::atomic_bool g_padHoldWarned{false};
std::atomic_bool g_llHookOk{false};
std::mutex g_logMutex;

// Independent diagnostic channel: this log works even when the named pipe is absent.
void localLog(const char* event, const char* detail) {
    std::lock_guard<std::mutex> lock(g_logMutex);
    wchar_t temp[MAX_PATH]{}, path[MAX_PATH]{};
    DWORD n=GetTempPathW(MAX_PATH,temp);
    if(n==0 || n>=MAX_PATH) return;
    if(swprintf_s(path, MAX_PATH, L"%sPhoneKitNativeInput.log", temp)<0) return;
    HANDLE f=CreateFileW(path,FILE_APPEND_DATA,FILE_SHARE_READ|FILE_SHARE_WRITE,nullptr,
                         OPEN_ALWAYS,FILE_ATTRIBUTE_NORMAL,nullptr);
    if(f==INVALID_HANDLE_VALUE) return;
    SYSTEMTIME st{}; GetLocalTime(&st);
    char line[768]{};
    int len=sprintf_s(line,"[%04u-%02u-%02u %02u:%02u:%02u.%03u] %s | %s\r\n",
        st.wYear,st.wMonth,st.wDay,st.wHour,st.wMinute,st.wSecond,st.wMilliseconds,
        event?event:"event",detail?detail:"");
    DWORD written=0;
    if(len>0) WriteFile(f,line,(DWORD)len,&written,nullptr);
    CloseHandle(f);
}
// While the web page owns the input, swallow the OS-level window-switching keys (Win,
// Alt+Tab, Ctrl+Esc, Alt+F4) so an accidental press cannot pull another app in front of
// the game and send the following mouse clicks to that app.
LRESULT CALLBACK llKeyboardProc(int nCode, WPARAM wParam, LPARAM lParam) {
    if(nCode==HC_ACTION && g_mode.load() && (wParam==WM_KEYDOWN || wParam==WM_SYSKEYDOWN)) {
        const KBDLLHOOKSTRUCT* k=(const KBDLLHOOKSTRUCT*)lParam;
        if(k) {
            const DWORD vk=k->vkCode;
            const bool alt=(GetAsyncKeyState(VK_MENU)&0x8000)!=0;
            const bool ctrl=(GetAsyncKeyState(VK_CONTROL)&0x8000)!=0;
            if(vk==VK_LWIN || vk==VK_RWIN || vk==VK_APPS) return 1;
            if(vk==VK_TAB && alt) return 1;
            if(vk==VK_ESCAPE && ctrl) return 1;
            if(vk==VK_F4 && alt) return 1;
        }
    }
    return CallNextHookEx(nullptr,nCode,wParam,lParam);
}
void keyboardBlockThread() {
    HHOOK h=SetWindowsHookExW(WH_KEYBOARD_LL,llKeyboardProc,g_module,0);
    if(!h) {
        char detail[128]{}; sprintf_s(detail,"SetWindowsHookExW failed; error=%lu",(unsigned long)GetLastError());
        localLog("ll_keyboard_hook_failed",detail);
        return;
    }
    g_llHookOk.store(true);
    localLog("ll_keyboard_hook_installed","WH_KEYBOARD_LL");
    MSG msg;
    while(g_running.load() && GetMessageW(&msg,nullptr,0,0)>0) {
        TranslateMessage(&msg); DispatchMessageW(&msg);
    }
    UnhookWindowsHookEx(h); g_llHookOk.store(false);
}
void pipeWrite(const char* s);
void reportStatus(const char* event, const char* detail) {
    char b[384]{};
    sprintf_s(b,"{\"t\":\"native_status\",\"event\":\"%s\",\"detail\":\"%s\",\"armed\":%s,\"active\":%s}\n",
        event?event:"",detail?detail:"",g_armed.load()?"true":"false",g_mode.load()?"true":"false");
    localLog(event,detail);
    pipeWrite(b);
}

void pipeWrite(const char* s) {
    std::lock_guard<std::mutex> lock(g_writeMutex);
    if(g_pipe==INVALID_HANDLE_VALUE) { localLog("pipe_write_skipped","pipe handle invalid"); return; }
    DWORD n=0; const DWORD len=(DWORD)strlen(s);
    if(!WriteFile(g_pipe,s,len,&n,nullptr) || n!=len) {
        char detail[160]{}; sprintf_s(detail,"WriteFile failed; error=%lu",(unsigned long)GetLastError());
        localLog("pipe_write_failed",detail);
        FlushFileBuffers(g_pipe);
    }
}
void reportMode() {
    char b[96]; sprintf_s(b,"{\"t\":\"native_mode\",\"active\":%s}\n",g_mode.load()?"true":"false"); pipeWrite(b);
}
void setMode(bool on) {
    std::lock_guard<std::mutex> guard(g_modeMutex);
    if(on==g_mode.load()) return;
    if(on) {
        g_owner=inputOwnerPush(g_module,"PhoneKit Web Input",kBlock);
        if(g_owner<=0) {
            localLog("input_owner_failed","inputOwnerPush returned non-positive owner");
            g_owner=0;
            pipeWrite("{\"t\":\"native_error\",\"where\":\"inputOwnerPush\",\"code\":-1}\n");
            return;
        }
        g_mode=true; localLog("native_mode_enabled","input owner acquired"); g_lastButtons=0; g_lastWheel=0; g_lastX=g_lastY=-1; g_lastInside=false;
        g_haveMouse=false; g_lastMx=g_lastMy=0.5f; g_vcx=g_vcy=0.5f; g_outsideFrames=0; g_padHoldWarned.store(false);
        g_gainYRatio=computeGainYRatio();
    } else {
        g_mode=false;
        localLog("native_mode_disabled","releasing input owner");
        if(g_owner>0) inputOwnerPop(g_owner);
        g_owner=0; g_lastButtons=0; g_lastX=g_lastY=-1; g_lastInside=false;
        g_haveMouse=false; g_vcx=g_vcy=0.5f; g_outsideFrames=0;
    }
    reportMode();
}
void keyboard(DWORD key, WORD repeats, BYTE scan, BOOL extended, BOOL alt, BOOL, BOOL up) {
    if(!g_armed.load()) return;
    if(key==VK_DOWN || key=='R' || key==VK_ESCAPE) {
        char detail[96]{}; sprintf_s(detail,"vk=%lu down=%s",(unsigned long)key,up?"false":"true");
        localLog("keyboard_hook_received",detail);
    }
    // VK_DOWN is the sole mode toggle. Only log receipt here; the toggle runs on the
    // script thread (see g_toggle_request) so inputOwnerPush/Pop never runs inside
    // ViceHook's keyboard callback.
    if(key==VK_DOWN) {
        if(!up) {
            reportStatus("down_received", "VK_DOWN");
            g_toggle_request.store(true);
        }
        blockGameKey(VK_DOWN);
        return;
    }
    // Ordinary-mode Escape is the in-app Back key. Swallow both edges so it can never
    // open GTA's pause menu while a RealWeb page is drawing on the handset screen
    // (opening the pause menu in that state has crashed the game), and ask the
    // runtime to return to the phone home screen.
    if(key==VK_ESCAPE && !g_mode.load()) {
        if(!up) {
            reportStatus("esc_received", "ordinary_mode_back");
            pipeWrite("{\"t\":\"return_home\"}\n");
        }
        blockGameKey(VK_ESCAPE);
        return;
    }
    // Independent fallback for ordinary-mode R. The VISE C callback also routes R;
    // duplicate close requests are harmless and this path helps diagnose callback gaps.
    if(key=='R' && !up && !g_mode.load()) {
        reportStatus("r_received", "ordinary_mode");
        pipeWrite("{\"t\":\"return_home\"}\n");
        blockGameKey('R');
        return;
    }
    if(!g_mode.load()) return;
    blockGameInput(VH_BLOCK_KEYBOARD);
    char text[64]{}; if(!up) keyToText(key,text,(int)sizeof(text));
    char escaped[192]{}; size_t j=0;
    for(size_t i=0;text[i] && j+6<sizeof(escaped);++i) {
      unsigned char c=(unsigned char)text[i];
      if(c=='\\' || c=='\"') { escaped[j++]='\\'; escaped[j++]=(char)c; }
      else if(c=='\n') { escaped[j++]='\\'; escaped[j++]='n'; }
      else if(c=='\r') { escaped[j++]='\\'; escaped[j++]='r'; }
      else if(c>=0x20) escaped[j++]=(char)c;
    }
    char b[512];
    const bool ctrl=(GetAsyncKeyState(VK_CONTROL)&0x8000)!=0, shift=(GetAsyncKeyState(VK_SHIFT)&0x8000)!=0;
    sprintf_s(b,"{\"t\":\"native_key\",\"vk\":%lu,\"scan\":%u,\"extended\":%s,\"alt\":%s,\"ctrl\":%s,\"shift\":%s,\"repeat\":%s,\"down\":%s,\"text\":\"%s\"}\n",
      (unsigned long)key,(unsigned)scan,extended?"true":"false",alt?"true":"false",ctrl?"true":"false",shift?"true":"false",repeats>1?"true":"false",up?"false":"true",escaped);
    pipeWrite(b);
}
void pollInput() {
    if(!g_mode.load()) return;
    blockGameInput(VH_BLOCK_MOUSE|VH_BLOCK_MOUSE_POINTER|VH_BLOCK_KEYBOARD);
    // Keep VODKA's mouse/keyboard->virtual-pad layer (camera look on the right stick,
    // Mouse1->RT, WASD->left stick) away from the game while the page has the input.
    if(!holdGamePad(g_module,"PhoneKit Web Input",kPadMask) && !g_padHoldWarned.exchange(true)) {
        localLog("pad_hold_inactive","holdGamePad returned FALSE");
    }
    VhMouse m{}; m.size=sizeof(m);
    const BOOL got=getMouseState(&m);
    if(!got || !m.inside) {
        // The game lost the foreground (another window opened) or the pointer left it.
        // Drive the web page's mouse-up cleanly and leave native mode instead of leaving
        // the input owner and the hidden cursor stuck over other programs.
        if(++g_outsideFrames>=8) {
            std::string line;
            {
                std::lock_guard<std::mutex> guard(g_modeMutex);
                if(g_lastInside || g_lastButtons) {
                    char b[128];
                    sprintf_s(b,"{\"t\":\"native_mouse\",\"inside\":false,\"buttons\":0}\n");
                    line=b;
                }
                g_lastButtons=0; g_lastInside=false;
            }
            if(!line.empty()) pipeWrite(line.c_str());
            const char* why=got ? "mouse_outside" : "game_not_foreground";
            localLog("auto_disabled",why);
            setMode(false);
            reportStatus("auto_disabled",why);
            g_outsideFrames=0;
        }
        return;
    }
    g_outsideFrames=0;
}

// Samples ViceHook's mouse state on its own timer instead of once per game frame (WAIT(0)
// capped it at the game's ~20 fps). getMouseState is documented as callable from any thread.
void mousePollLoop() {
    while(g_running.load()) {
        if(!g_mode.load()) { Sleep(4); continue; }
        VhMouse m{}; m.size=sizeof(m);
        const BOOL got=getMouseState(&m);
        std::string out;
        {
            std::lock_guard<std::mutex> guard(g_modeMutex);
            if(!g_mode.load()) continue;
            if(!got || !m.inside) continue; // pollInput handles leaving at game-frame cadence
            if(!g_haveMouse) {
                // First reading in pointer-hold mode can still be the pinned absolute cursor
                // position; start from the page centre and integrate what follows.
                g_haveMouse=true; g_lastMx=0.5f; g_lastMy=0.5f;
            } else {
                const float gain=5.0f; // 1:1-ish mouse movement across the 345px phone page
                // Same kinetic gain on both axes (corrected for window vs phone aspect);
                // see computeGainYRatio().
                float dx=(m.x-g_lastMx)*gain, dy=(m.y-g_lastMy)*gain*g_gainYRatio;
                if(dx>0.5f) dx=0.5f; else if(dx<-0.5f) dx=-0.5f;
                if(dy>0.5f) dy=0.5f; else if(dy<-0.5f) dy=-0.5f;
                g_vcx+=dx; g_vcy+=dy;
                if(g_vcx<0.0f) g_vcx=0.0f; else if(g_vcx>1.0f) g_vcx=1.0f;
                if(g_vcy<0.0f) g_vcy=0.0f; else if(g_vcy>1.0f) g_vcy=1.0f;
                g_lastMx=m.x; g_lastMy=m.y;
            }
            int32_t x=(int32_t)(g_vcx*65535.0f), y=(int32_t)(g_vcy*65535.0f);
            int32_t wheel=g_lastInside ? (m.wheel-g_lastWheel) : 0;
            if(!g_lastInside || x!=g_lastX||y!=g_lastY||m.buttons!=g_lastButtons||wheel!=0) {
                char b[256];
                sprintf_s(b,"{\"t\":\"native_mouse\",\"inside\":true,\"x\":%ld,\"y\":%ld,\"buttons\":%lu,\"wheel\":%ld}\n",
                    (long)x,(long)y,(unsigned long)m.buttons,(long)wheel);
                out=b;
                g_lastX=x; g_lastY=y; g_lastButtons=m.buttons; g_lastWheel=m.wheel; g_lastInside=true;
            }
        }
        if(!out.empty()) pipeWrite(out.c_str());
        Sleep(2);
    }
}
void pipeThread() {
  while(g_running.load()) {
    localLog("pipe_create_attempt","CreateNamedPipeW");
    HANDLE p=CreateNamedPipeW(kPipe,PIPE_ACCESS_DUPLEX,
        PIPE_TYPE_BYTE|PIPE_READMODE_BYTE|PIPE_WAIT,1,4096,4096,1000,nullptr);
    if(p==INVALID_HANDLE_VALUE) {
      char detail[160]{}; sprintf_s(detail,"CreateNamedPipeW failed; error=%lu",(unsigned long)GetLastError());
      localLog("pipe_create_failed",detail); Sleep(1000); continue;
    }
    g_pipe=p;
    localLog("pipe_create_success","PhoneKitNativeInput");
    localLog("pipe_waiting","ConnectNamedPipe");
    BOOL ok=ConnectNamedPipe(p,nullptr)?TRUE:(GetLastError()==ERROR_PIPE_CONNECTED);
    if(ok) {
      g_pipeReady=true;
      localLog("pipe_connected","Host connected");
      char buf[256]; std::string line;
      // The pipe handle is synchronous: a blocked ReadFile on the same handle would make
      // pipeWrite() from the input hooks wait forever. Poll with PeekNamedPipe instead and
      // only read when bytes are waiting.
      while(g_running.load()) {
        DWORD avail=0;
        if(!PeekNamedPipe(p,nullptr,0,nullptr,&avail,nullptr)) {
          char detail[160]{}; sprintf_s(detail,"PeekNamedPipe failed; error=%lu",(unsigned long)GetLastError());
          localLog("pipe_read_ended",detail);
          break;
        }
        if(avail==0) { Sleep(2); continue; }
        DWORD n=0;
        if(!ReadFile(p,buf,sizeof(buf)-1,&n,nullptr) || n==0) {
          char detail[160]{}; sprintf_s(detail,"ReadFile ended; error=%lu bytes=%lu",
              (unsigned long)GetLastError(),(unsigned long)n);
          localLog("pipe_read_ended",detail);
          break;
        }
        buf[n]=0; line.append(buf,n);
        size_t pos;
        while((pos=line.find('\n'))!=std::string::npos) {
          std::string cmd=line.substr(0,pos); line.erase(0,pos+1);
          if(cmd=="ARM 1") {
            g_armed=true; localLog("arm_received","ARM 1");
            reportStatus("armed","ARM 1"); reportMode();
          } else if(cmd=="ARM 0") {
            g_armed=false; localLog("arm_received","ARM 0");
            setMode(false); reportStatus("disarmed","ARM 0"); reportMode();
          } else if(cmd=="QUIT") {
            localLog("quit_received","Host sent QUIT"); g_running=false; break;
          } else {
            localLog("unknown_pipe_command",cmd.c_str());
          }
        }
      }
    } else {
      char detail[160]{}; sprintf_s(detail,"ConnectNamedPipe failed; error=%lu",(unsigned long)GetLastError());
      localLog("pipe_connect_failed",detail);
    }
    g_pipeReady=false; g_pipe=INVALID_HANDLE_VALUE; g_armed=false;
    localLog("pipe_disconnected","closing named pipe");
    DisconnectNamedPipe(p); CloseHandle(p); setMode(false);
  }
}
void scriptMain(){
  // ViceHook can load/run this ASI more than once (a second module copy registered later).
  // Only the first copy may own the named pipe, the keyboard hook and the input owner;
  // extra copies otherwise spin on CreateNamedPipeW(ERROR_PIPE_BUSY) every second forever.
  HANDLE inst=CreateMutexA(nullptr,FALSE,"Local\\PhoneKitNativeInput.ASI.instance");
  if(inst && GetLastError()==ERROR_ALREADY_EXISTS) {
      localLog("duplicate_instance_skipped","another PhoneKitNativeInput instance owns the pipe");
      CloseHandle(inst);
      return;
  }
  timeBeginPeriod(1); // keep the 4 ms mouse sampler at its intended cadence
  keyboardHandlerRegister(keyboard);
  std::thread(pipeThread).detach();
  std::thread(keyboardBlockThread).detach();
  std::thread(mousePollLoop).detach();
  while(g_running.load()){
    if(g_toggle_request.exchange(false)) {
      bool want=!g_mode.load();
      localLog("toggle_processing", want?"enabling":"disabling");
      setMode(want);
      reportStatus("down_processed", g_mode.load() ? "enabled" : "disabled");
    }
    pollInput(); WAIT(0);
  }
  keyboardHandlerUnregister(keyboard); setMode(false);
  timeEndPeriod(1);
}
}
BOOL APIENTRY DllMain(HMODULE m,DWORD reason,LPVOID){
 if(reason==DLL_PROCESS_ATTACH){g_module=m;DisableThreadLibraryCalls(m);scriptRegister(m,scriptMain);}
 else if(reason==DLL_PROCESS_DETACH){g_running=false;setMode(false);scriptUnregister(m);}
 return TRUE;
}
