namespace std::meta {
using info = decltype(^^int);
consteval const char* name_of(info);
}
struct S { int member; };
consteval const char* name() { return std::meta::name_of(^^S::member); }
const char* f() { constexpr const char* q = name(); return q; }
