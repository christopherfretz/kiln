export module implicit_assign_virtual;
export {
struct B {
  virtual B &operator=(const B &);
  virtual B &operator=(B &&);
  int b;
};
struct D : B {
  B &operator=(const B &) override;
  B &operator=(B &&) override;
  B m[2];
  D &operator=(const D &) = default;
  D &operator=(D &&) = default;
};
inline void assign(D &a, D &b) {
  a = b;
  a = static_cast<D &&>(b);
}
}
