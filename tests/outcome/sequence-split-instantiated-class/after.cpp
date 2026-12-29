template<class T> struct S { int a; };
namespace n {
S<int> d(S<int>);
auto p = &d;
}
namespace n {
S<int> c;
}
