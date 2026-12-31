#ifndef _WIN32_WINNT
#define _WIN32_WINNT 0x0601
#endif
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>
#include <timeapi.h>
#include <atomic>
#include <string>
#include <thread>
#include <mutex>
#include <cstdio>
#include <cstring>
#include <vector>
#include <algorithm>
#include <cctype>
#include <exception>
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
std::atomic<DWORD> g_keyboardThreadId{0};
std::atomic_bool g_blockWindowKeys{true};
std::atomic_bool g_blockCaptureMediaKeys{false};
bool g_inputShieldEnabled=true;
bool g_inputShieldRequireComplete=true;
std::vector<std::string> g_excludedPlugins;
std::thread g_pipeWorker, g_keyboardWorker, g_mouseWorker;
HANDLE g_instanceMutex=nullptr;
std::mutex g_logMutex;
// Owner ids we pushed for every other loaded ViceHook plugin while the page has input.
// A plugin with an owner below the top one gets no key presses in its keyboard handler,
// which silences other mods' hotkeys without touching their files or settings.
std::vector<int> g_shieldOwners;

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
// Alt+Tab, Ctrl+Esc, Alt+F4, Alt+Esc, Alt+Space, media/browser launch keys) so an
// accidental press cannot pull another app in front of the game. Regular keys are left
// alone here; other mods' hotkeys are silenced through ViceHook's input-owner stack.
LRESULT CALLBACK llKeyboardProc(int nCode, WPARAM wParam, LPARAM lParam) {
    if(nCode==HC_ACTION && g_mode.load() && (wParam==WM_KEYDOWN || wParam==WM_SYSKEYDOWN)) {
        const KBDLLHOOKSTRUCT* k=(const KBDLLHOOKSTRUCT*)lParam;
        if(k) {
            const DWORD vk=k->vkCode;
            const bool alt=(GetAsyncKeyState(VK_MENU)&0x8000)!=0;
            const bool ctrl=(GetAsyncKeyState(VK_CONTROL)&0x8000)!=0;
            if(g_blockWindowKeys.load()) {
                if(vk==VK_LWIN || vk==VK_RWIN || vk==VK_APPS) return 1;
                if(vk==VK_TAB && alt) return 1;
                if(vk==VK_ESCAPE && (ctrl || alt)) return 1;
                if(vk==VK_F4 && alt) return 1;
                if(vk==VK_SPACE && alt) return 1;
            }
            if(g_blockCaptureMediaKeys.load() &&
               (vk==VK_SNAPSHOT || vk==VK_SLEEP || (vk>=0xA6 && vk<=0xB7))) return 1;
        }
    }
    return CallNextHookEx(nullptr,nCode,wParam,lParam);
}
void keyboardBlockThread() {
    MSG msg{};
    // Create this thread's message queue before publishing its id so shutdown can
    // reliably post WM_QUIT even when it races thread startup.
    PeekMessageW(&msg,nullptr,WM_USER,WM_USER,PM_NOREMOVE);
    g_keyboardThreadId.store(GetCurrentThreadId());
    HHOOK h=SetWindowsHookExW(WH_KEYBOARD_LL,llKeyboardProc,g_module,0);
    if(!h) {
        char detail[128]{}; sprintf_s(detail,"SetWindowsHookExW failed; error=%lu",(unsigned long)GetLastError());
        localLog("ll_keyboard_hook_failed",detail);
        g_keyboardThreadId.store(0);
        return;
    }
    g_llHookOk.store(true);
    localLog("ll_keyboard_hook_installed","WH_KEYBOARD_LL");
    while(g_running.load() && GetMessageW(&msg,nullptr,0,0)>0) {
        TranslateMessage(&msg); DispatchMessageW(&msg);
    }
    UnhookWindowsHookEx(h); g_llHookOk.store(false);
    g_keyboardThreadId.store(0);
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
    }
}
void reportMode() {
    char b[96]; sprintf_s(b,"{\"t\":\"native_mode\",\"active\":%s}\n",g_mode.load()?"true":"false"); pipeWrite(b);
}
// Read settings from PhoneKitNativeInput.ini beside this ASI. The default is to shield
// other loaded ViceHook plugins, but users can explicitly leave selected plugins alone.
void loadInputConfig() {
    char path[MAX_PATH]{};
    DWORD n=GetModuleFileNameA(g_module,path,MAX_PATH);
    if(n==0 || n>=MAX_PATH) {
        localLog("config_path_failed","GetModuleFileNameA failed; using safe defaults");
        return;
    }
    char* slash=strrchr(path,'\\');
    if(!slash) slash=strrchr(path,'/');
    if(!slash) return;
    strcpy_s(slash+1,MAX_PATH-(size_t)(slash+1-path),"PhoneKitNativeInput.ini");
    g_inputShieldEnabled=GetPrivateProfileIntA("InputShield","enabled",1,path)!=0;
    g_inputShieldRequireComplete=GetPrivateProfileIntA("InputShield","require_complete",1,path)!=0;
    g_blockWindowKeys=GetPrivateProfileIntA("SystemKeys","block_window_keys",1,path)!=0;
    g_blockCaptureMediaKeys=GetPrivateProfileIntA("SystemKeys","block_screenshot_media_keys",0,path)!=0;
    char excludes[2048]{};
    GetPrivateProfileStringA("InputShield","exclude_plugins","",excludes,(DWORD)sizeof(excludes),path);
    g_excludedPlugins.clear();
    char* context=nullptr;
    for(char* token=strtok_s(excludes,";,",&context);token;token=strtok_s(nullptr,";,",&context)) {
        while(*token && isspace((unsigned char)*token)) ++token;
        size_t len=strlen(token);
        while(len && isspace((unsigned char)token[len-1])) token[--len]='\0';
        if(len) g_excludedPlugins.emplace_back(token);
    }
    char detail[256]{};
    sprintf_s(detail,"shield=%d require_complete=%d excluded=%u block_window=%d block_media=%d",
        g_inputShieldEnabled?1:0,g_inputShieldRequireComplete?1:0,
        (unsigned)g_excludedPlugins.size(),g_blockWindowKeys.load()?1:0,g_blockCaptureMediaKeys.load()?1:0);
    localLog("config_loaded",detail);
}
bool isPluginExcluded(const char* name) {
    for(const auto& item:g_excludedPlugins) if(_stricmp(item.c_str(),name)==0) return true;
    return false;
}
void releaseKeyShield();
// ViceHook suppresses a plugin's keyboard handler whenever that plugin has an input owner
// below the top owner. Temporary zero-block owners therefore silence other mods' hotkeys
// without changing their files. If strict mode is enabled, any failure rolls back the whole
// shield rather than entering a partially isolated state.
bool engageKeyShield() {
    g_shieldOwners.clear();
    if(!g_inputShieldEnabled) {
        localLog("key_shield_disabled","InputShield.enabled=0");
        return true;
    }
    const int count=getPluginCount();
    int excluded=0, failed=0, considered=0;
    for(int i=0;i<count;++i) {
        char name[260]{}; uint32_t err=0;
        if(getPluginInfo(i,name,(int)sizeof(name),&err)<0 || err!=0 || !name[0]) continue;
        HMODULE mod=GetModuleHandleA(name);
        if(mod==g_module) continue;
        if(isPluginExcluded(name)) { ++excluded; continue; }
        ++considered;
        if(!mod) {
            ++failed; localLog("key_shield_module_not_found",name); continue;
        }
        // Leave one slot for RealWeb itself. ViceHook has a global limit of 64 owners;
        // existing menus may consume some of those slots, in which case Push will fail.
        if(g_shieldOwners.size()>=63) {
            ++failed; localLog("key_shield_limit_reached",name); continue;
        }
        const int id=inputOwnerPush(mod,"RealWeb key shield",0);
        if(id>0) g_shieldOwners.push_back(id);
        else { ++failed; localLog("key_shield_push_failed",name); }
    }
    char detail[256]{};
    sprintf_s(detail,"shielded=%u considered=%d excluded=%d failed=%d plugins=%d",
        (unsigned)g_shieldOwners.size(),considered,excluded,failed,count);
    localLog("key_shield_result",detail);
    if(failed>0 && g_inputShieldRequireComplete) {
        releaseKeyShield();
        localLog("key_shield_aborted","strict mode: partial shielding is not allowed");
        return false;
    }
    return true;
}
void releaseKeyShield() {
    if(g_shieldOwners.empty()) return;
    const int n=(int)g_shieldOwners.size();
    for(auto it=g_shieldOwners.rbegin(); it!=g_shieldOwners.rend(); ++it) inputOwnerPop(*it);
    g_shieldOwners.clear();
    char detail[64]{}; sprintf_s(detail,"popped=%d",n);
    localLog("key_shield_released",detail);
}
void setMode(bool on, bool notify=true) {
    std::lock_guard<std::mutex> guard(g_modeMutex);
    if(on==g_mode.load()) return;
    if(on) {
        if(!engageKeyShield()) {
            localLog("input_mode_refused","complete key shielding could not be established");
            pipeWrite("{\"t\":\"native_error\",\"where\":\"input_shield\",\"code\":-2}\n");
            if(notify) reportMode();
            return;
        }
        g_owner=inputOwnerPush(g_module,"PhoneKit Web Input",kBlock);
        if(g_owner<=0) {
            releaseKeyShield();
            localLog("input_owner_failed","inputOwnerPush returned non-positive owner");
            g_owner=0;
            pipeWrite("{\"t\":\"native_error\",\"where\":\"inputOwnerPush\",\"code\":-1}\n");
            return;
        }
        g_mode=true; localLog("native_mode_enabled","input owner acquired");
        if(!g_llHookOk.load()) localLog("system_shortcut_shield_unavailable","WH_KEYBOARD_LL hook is not installed");
        g_lastButtons=0; g_lastWheel=0; g_lastX=g_lastY=-1; g_lastInside=false;
        g_haveMouse=false; g_lastMx=g_lastMy=0.5f; g_vcx=g_vcy=0.5f; g_outsideFrames=0; g_padHoldWarned.store(false);
        g_gainYRatio=computeGainYRatio();
    } else {
        g_mode=false;
        localLog("native_mode_disabled","releasing input owner");
        if(g_owner>0) inputOwnerPop(g_owner);
        g_owner=0;
        releaseKeyShield();
        g_lastButtons=0; g_lastX=g_lastY=-1; g_lastInside=false;
        g_haveMouse=false; g_vcx=g_vcy=0.5f; g_outsideFrames=0;
    }
    if(notify) reportMode();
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
    // Keyboard/mouse (native input) mode: Escape is the browser Back key. Handle it in the
    // host so external pages go back in history; do not forward it to the page as a plain
    // key (ESC also stops page loads or exits fullscreen there) and keep the game from
    // seeing it.
    if(key==VK_ESCAPE && g_mode.load()) {
        blockGameKey(VK_ESCAPE);
        blockGameInput(VH_BLOCK_KEYBOARD);
        if(!up && repeats<=1) {
            reportStatus("esc_received", "native_mode_browser_back");
            pipeWrite("{\"t\":\"browser_back\"}\n");
        }
        return;
    }
    // Independent fallback for ordinary-mode R. The VISE C callback also routes R;
    // duplicate requests are debounced by the Host. On an external page R returns to
    // RealWeb's own home page first; on the home page it exits to the phone home screen.
    if(key=='R' && !up && repeats<=1 && !g_mode.load()) {
        reportStatus("r_received", "ordinary_mode");
        pipeWrite("{\"t\":\"return_app_home\"}\n");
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
      localLog("pipe_create_failed",detail); Sleep(100); continue;
    }
    {
      std::lock_guard<std::mutex> lock(g_writeMutex);
      g_pipe=p;
    }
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
    g_pipeReady=false; g_armed=false;
    {
      std::lock_guard<std::mutex> lock(g_writeMutex);
      if(g_pipe==p) g_pipe=INVALID_HANDLE_VALUE;
    }
    localLog("pipe_disconnected","closing named pipe");
    DisconnectNamedPipe(p); CloseHandle(p);
    setMode(false,g_running.load());
  }
}
void requestShutdown() {
    g_running.store(false);
    g_armed.store(false);
    g_toggle_request.store(false);
    const DWORD tid=g_keyboardThreadId.load();
    if(tid) PostThreadMessageW(tid,WM_QUIT,0,0);
}
void onPluginUnload() {
    // ViceHook calls this on the script thread before ending the script/DLL. Keep this
    // callback non-blocking; scriptMain performs the actual joins after its next WAIT.
    requestShutdown();
}
void joinWorkers() {
    requestShutdown();
    if(g_pipeWorker.joinable()) CancelSynchronousIo(g_pipeWorker.native_handle());
    if(g_keyboardWorker.joinable()) {
        const DWORD tid=g_keyboardThreadId.load();
        if(tid) PostThreadMessageW(tid,WM_QUIT,0,0);
    }
    if(g_pipeWorker.joinable()) g_pipeWorker.join();
    if(g_keyboardWorker.joinable()) g_keyboardWorker.join();
    if(g_mouseWorker.joinable()) g_mouseWorker.join();
}
void scriptMain(){
  // ViceHook can load/run this ASI more than once (a second module copy registered later).
  // Only the first copy may own the named pipe, the keyboard hook and the input owner.
  SetLastError(ERROR_SUCCESS);
  g_instanceMutex=CreateMutexA(nullptr,FALSE,"Local\\PhoneKitNativeInput.ASI.instance");
  if(!g_instanceMutex) {
      localLog("instance_mutex_failed","CreateMutexA failed; refusing duplicate-prone startup");
      return;
  }
  if(GetLastError()==ERROR_ALREADY_EXISTS) {
      localLog("duplicate_instance_skipped","another PhoneKitNativeInput instance owns the pipe");
      CloseHandle(g_instanceMutex); g_instanceMutex=nullptr;
      return;
  }
  if(!g_running.load()) { if(g_instanceMutex) CloseHandle(g_instanceMutex); g_instanceMutex=nullptr; return; }
  loadInputConfig();
  timeBeginPeriod(1); // keep the 2 ms mouse sampler at its intended cadence
  keyboardHandlerRegister(keyboard);
  try {
      g_pipeWorker=std::thread(pipeThread);
      g_keyboardWorker=std::thread(keyboardBlockThread);
      g_mouseWorker=std::thread(mousePollLoop);
  } catch(const std::exception& e) {
      localLog("worker_start_failed",e.what());
      requestShutdown();
  } catch(...) {
      localLog("worker_start_failed","unknown exception");
      requestShutdown();
  }
  while(g_running.load()){
    if(g_toggle_request.exchange(false)) {
      bool want=!g_mode.load();
      localLog("toggle_processing", want?"enabling":"disabling");
      setMode(want);
      reportStatus("down_processed", g_mode.load() ? "enabled" : "disabled");
    }
    pollInput(); WAIT(0);
  }
  // Release all ViceHook state while the module is still loaded. The worker threads are
  // joined before scriptMain returns, so no detached thread can execute unloaded code.
  keyboardHandlerUnregister(keyboard);
  setMode(false,false);
  joinWorkers();
  timeEndPeriod(1);
  if(g_instanceMutex) { CloseHandle(g_instanceMutex); g_instanceMutex=nullptr; }
}
}
BOOL APIENTRY DllMain(HMODULE m,DWORD reason,LPVOID reserved){
 if(reason==DLL_PROCESS_ATTACH){
     g_module=m; DisableThreadLibraryCalls(m);
     unloadHandlerRegister(m,onPluginUnload);
     scriptRegister(m,scriptMain);
 }
 else if(reason==DLL_PROCESS_DETACH){
     // Never call inputOwnerPop, take our mutexes, or write to the pipe under Loader Lock.
     g_running.store(false); g_armed.store(false);
     if(reserved==nullptr) scriptUnregister(m); // documented by ViceHook as DllMain-safe
 }
 return TRUE;
}
