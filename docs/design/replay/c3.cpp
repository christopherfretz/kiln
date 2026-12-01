namespace a { extern "C" int cf(int x = 1); }
namespace b { extern "C" int cf(int x); }
int r1 = a::cf();
#ifdef BAD
int r2 = b::cf();
#endif
