namespace acme { extern "C" int _Z6legacy() { return 5; } }
using acme::_Z6legacy;
#pragma weak a = _Z6legacy
