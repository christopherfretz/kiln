using info = decltype(^^int);
namespace legacy { namespace detail { }
  struct T { using X = int; int m; };
  void on_open();
  void ov(int); void ov(long);
  using A = T;
  template<class U> struct Tm { };
  template<class U> void ft(U);
  enum E { e1 };
}
namespace la = legacy::detail;
template<info R> concept NotNull = R != info{};
template<info R> struct Gen { using Y = int; Y y; };
template<info R> using Al = Gen<R>;
template<info R> requires NotNull<R> void hits() { typename Gen<R>::Y y{}; }
template<info R> struct Tw { using Q = typename Gen<R>::Y; };
template<class C> void ded(C) { typename C::Y y{}; }
void use() {
  hits<^^legacy::T>(); hits<^^legacy::on_open>(); hits<^^legacy::A>(); hits<^^legacy::T::m>();
  hits<^^legacy::detail>(); hits<^^la>(); hits<^^legacy::Tm>(); hits<^^legacy::Tm<legacy::T>>();
  hits<^^legacy::ft>(); hits<^^legacy::ft<int>>(); hits<^^legacy::ft<long>>(); hits<^^legacy::e1>();
  Tw<^^legacy::T>::Q a{}; Al<^^legacy::T> b{}; ded(b); Al<^^legacy::on_open> c{}; ded(c);
}
