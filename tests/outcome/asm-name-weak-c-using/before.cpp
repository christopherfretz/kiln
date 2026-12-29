namespace legacy { extern "C" int _Z6legacy() { return 5; } }
using legacy::_Z6legacy;
#pragma weak a = _Z6legacy
