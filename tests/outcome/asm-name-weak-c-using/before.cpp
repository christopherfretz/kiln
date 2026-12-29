namespace legacy { extern "C" int _Ztarget() { return 5; } }
using legacy::_Ztarget;
#pragma weak a = _Ztarget
