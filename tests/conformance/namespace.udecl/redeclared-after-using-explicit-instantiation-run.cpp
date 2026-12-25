// [dcl.fct.default]/4, [temp.explicit]: an explicit instantiation of a
// class template's member function is no redeclaration that could hold its
// default arguments: found through an older using-declaration, the member
// keeps the template's (WP-5941).
//@ expect: run
template <class T> struct S {
  static int m(int, int = 5);
};
template <class T> int S<T>::m(int, int b) { return b; }
struct D : S<int> {
  using S<int>::m;
};
template int S<int>::m(int, int);
int main() { return D::m(0) == 5 ? 0 : 1; }
