using info = decltype(^^int);
namespace legacy { struct T { int m; }; void on_open() { } namespace inner { inline int z = 0; } }
template<info R> struct Gen { using X = typename [:R:]; X x; };
template<info R> void call() { [:R:](); }
template<info R> int rd(legacy::T t) { return t.[:R:]; }
template<info R> int nsv() { return [:R:]::z; }
Gen<^^legacy::T> g;
int use() { call<^^legacy::on_open>(); return rd<^^legacy::T::m>({1}) + nsv<^^legacy::inner>(); }
