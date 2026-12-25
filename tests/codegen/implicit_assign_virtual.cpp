// [class.copy.assign]/12: an implicit or defaulted assignment operator
// assigns a base, a member and an array element by a direct call of the
// subobject's own operator=, never through the vtable.
struct B {
  virtual B &operator=(const B &);
  virtual B &operator=(B &&);
  int b;
};
struct C {
  virtual C &operator=(const C &) = 0;
  virtual C &operator=(C &&) = 0;
  int c;
};
C &C::operator=(const C &) { return *this; }
C &C::operator=(C &&) { return *this; }

struct D : B, C {
  B &operator=(const B &) override;
  B &operator=(B &&) override;
  C &operator=(const C &) override;
  C &operator=(C &&) override;
  D &operator=(const D &) = default;
  D &operator=(D &&) = default;
};
void in_class(D &a, D &b) {
  a = b;
  a = static_cast<D &&>(b);
}

struct V : virtual B {
  V &operator=(const B &) override;
  V &operator=(B &&) override;
};
void covariant_virtual_base(V &a, V &b) {
  a = b;
  a = static_cast<V &&>(b);
}

struct M {
  B one;
  B many[3];
  union {
    int i;
    float f;
  };
  M &operator=(const M &);
  M &operator=(M &&);
};
M &M::operator=(const M &) = default;
M &M::operator=(M &&) = default;

template <class T> struct P {
  virtual P &operator=(const P &) = 0;
};
template <class T> P<T> &P<T>::operator=(const P &) { return *this; }
template <class T> struct Q final : P<T> {
  P<T> &operator=(const P<T> &) override;
  Q &operator=(const Q &) = default;
};
void pure_template(Q<int> &a, Q<int> &b) { a = b; }
