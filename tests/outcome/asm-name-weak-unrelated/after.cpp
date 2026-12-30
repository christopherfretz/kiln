namespace acme { extern "C" int _Ztarget() { return 5; } }
using acme::_Ztarget;
#pragma weak a = _Ztarget
