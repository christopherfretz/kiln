namespace acme { extern "C" { int _Ztarget = 3; } }
extern "C" int _Ztarget;
#pragma weak a = _Ztarget
