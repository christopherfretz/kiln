export module icspec;
export template <class T> struct Q {
  int v;
  template <class U> explicit Q(U *) : v(1) {}
  template <> Q(T) : v(2) {}
};
