export module member_using_mod;

export struct B {
  using Ty = int;
  enum E { EV = 1 };
  int m;
  int g() { return 1; }
  int h() { return 2; }
  static inline int s = 3;
  template <class U> int mt(U) { return 5; }
  template <class U> static constexpr int vt = 6;
  template <class U> struct NT { U v; };
};

export struct DD : B {
  using B::Ty;
  using B::EV;
  using B::m;
  using B::g;
  using B::h;
  using B::s;
  using B::mt;
  using B::vt;
  using B::NT;
  int h(int) { return 4; }
  Ty f(NT<int> *) {
    return static_cast<Ty>(EV) + m + this->m + DD::m + g() + h() + h(1)
         + s + mt(1) + mt<int>(1);
  }
};

export template <class T> struct Base {
  using Ty = T;
  T m;
  int g() { return 1; }
  template <class U> int mt(U) { return 5; }
  template <class U> static constexpr int vt = 6;
};

export template <class T> struct DT : Base<T> {
  using typename Base<T>::Ty;
  using Base<T>::m;
  using Base<T>::g;
  using Base<T>::mt;
  using Base<T>::vt;
  Ty f() {
    return m + this->m + DT::m + g() + mt(1) + this->template mt<int>(1)
         + this->template vt<int> + DT::template vt<int>;
  }
};
