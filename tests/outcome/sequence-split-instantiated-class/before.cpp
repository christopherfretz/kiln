template<class T> struct S { int a; };
namespace n {
S<int> d(S<int>);
auto p = &d;
S<int> c;
}
