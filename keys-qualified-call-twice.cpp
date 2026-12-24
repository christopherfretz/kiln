template <class T, bool E = true> struct H;
template <class T> struct H<T, true> { int get(); };
template <class F> struct B : H<F> {
  using ebo = H<F>;
  void swap(B &x) { ebo::get(); x.ebo::get(); }
};
void f(B<int> &a) { a.swap(a); }
