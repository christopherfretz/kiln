// Debug info: the member functions of another class that a class befriends are
// not among its DW_TAG_member/DW_TAG_subprogram elements, only its own are,
// and it has no vtable pointer (WP-5993).
//@ args: -g
struct M {
  int m();
  static int s();
  virtual int v();
  M& operator=(const M&);
};
struct P {
  friend int M::m();
  friend int M::s();
  friend int M::v();
  friend M& M::operator=(const M&);
  int own();
  int i;
};
P p;
int P::own() { return i; }
