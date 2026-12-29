namespace num {
struct Val { int x; };
inline int norm(Val v, int) { return v.x; }
}
namespace wide {
template<class T> struct Box { Box(T v) : held(v) {} T held; };
int norm(Box<num::Val> b, long);
}
namespace num {
inline int twice(Val v) { return norm(v, 0) * 2; }
int use(Val v) { return twice(v); }
}
