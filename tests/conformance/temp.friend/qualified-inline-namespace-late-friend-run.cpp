// A dependent friend qualified by the outer namespace can bind to a
// matching function declared there before instantiation.
//@ expect: run
//@ std: c++20
//@ strict-diags

namespace acme { inline namespace v1 { int h(int); } }
template<class T> struct S {
  friend int ::acme::h(T);
private:
  static constexpr int secret = 73;
};
namespace acme { int h(long) { return S<long>::secret; } }
int main() { return acme::h(1L) == 73 ? 0 : 1; }
