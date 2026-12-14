namespace mason {
template <class I, class F> int map_iterator(I, F);
namespace sys {
inline unsigned char getSwappedBytes(unsigned char c) { return c; }
inline short getSwappedBytes(short c) { return c; }
}
}
namespace llvm {
using ::mason::map_iterator;
template <class R, class F> int map_range(R r, F f) { return map_iterator(r, f); }
inline int g() { return map_range(1, 2); }
namespace sys {
using ::mason::sys::getSwappedBytes;
template <class T> void swapByteOrder(T &v) { v = getSwappedBytes(v); }
inline void h() { short s = 0; swapByteOrder(s); }
}
struct APInt {};
APInt operator*(APInt, unsigned long);
}
namespace mason {
using ::llvm::operator*;
template <class T> T twice(T a) { return a * 2ul; }
inline ::llvm::APInt k(::llvm::APInt a) { return twice(a); }
}
namespace source {
inline int combine(short v) { return v; }
inline int combine(double v) { return int(v); }
}
namespace left {
using source::combine;
}
namespace leaf {
using left::combine;
}
namespace extra {
inline int combine(int v) { return v; }
}
namespace right {
using source::combine;
using extra::combine;
}
namespace late {
inline int combine(char v) { return v; }
}
namespace call_site {
using namespace leaf;
using namespace right;
template<class T> int bridge_call(T v) { return combine(v); }
using late::combine;
using right::combine;
inline int instantiate() { return bridge_call(short(1)); }
}
namespace extra_ops {
using llvm::operator*;
}
namespace op_site {
using namespace mason;
using namespace extra_ops;
template<class T> T mul(T a) { return a * 3ul; }
inline llvm::APInt instantiate(llvm::APInt a) { return mul(a); }
}
namespace qualified_forwarders {
using namespace leaf;
using namespace right;
}
namespace client {
template<class T> auto qualified_call(T value) {
    return qualified_forwarders::combine(value);
}
inline int instantiate() { return qualified_call(short(1)); }
template<class T> void deferred(T value) { T::unknown(value); }
}
namespace route_source {
constexpr int replaced_pick(int) { return 1; }
}
namespace route_short {
using route_source::replaced_pick;
}
namespace route_source {
constexpr int replaced_pick(long) { return 2; }
}
namespace route_wide {
using route_source::replaced_pick;
}
namespace route_late {
using route_source::replaced_pick;
}
namespace replaced_scope {
using route_short::replaced_pick;
using route_wide::replaced_pick;
template<class T> constexpr int call(T v) { return replaced_pick(v); }
template<class T> constexpr int qualified_call(T v) { return replaced_scope::replaced_pick(v); }
using route_late::replaced_pick;
inline int instantiate() { return call(1) + qualified_call(1); }
}
