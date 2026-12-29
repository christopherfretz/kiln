extern "C" int f() { return 1; }
extern "C" int h() { return 2; }
extern "C" int g() __attribute__((alias("f")));
extern "C" int (*ra())() { return f; }
extern "C" int (*rb())() { return f; }
extern "C" int i() __attribute__((ifunc("ra")));
extern "C" int same() __attribute__((alias("f")));
namespace n {
int target() { return 3; }
template <class T> int first() { int later(); return later(); }
int later() __attribute__((alias("_ZN1n6targetEv")));
template <class T> struct Q { friend int after_friend(); };
int after_friend() __attribute__((alias("_ZN1n6targetEv")));
}
