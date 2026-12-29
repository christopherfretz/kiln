namespace d {
struct State {
  unsigned long a0 = 0, a1 = 0;
  State &operator=(const State &o) {
    a0 = o.a0;
    a1 = o.a1;
    return *this;
  }
  static State make(const char *s, unsigned long start) {
    State st{};
    st.a0 = start;
    st.add(s);
    return st;
  }
  static State other(const char *s, unsigned long start) {
    State st{};
    st.a0 = start;
    st.add(s);
    return st;
  }
  void add(const char *s) {
    a0 += (unsigned char)s[0];
    a1 ^= a0;
  }
};
struct Holder {
  char bytes[64];
  State state;
  unsigned long start;
  template <class T>
  char *step(unsigned long &length, char *p, char *e, T data) {
    if (length == 0) {
      state = state.make(bytes, start);
      length = 64;
    } else {
      state.add(bytes);
      length += 64;
    }
    return p;
  }
};
} // namespace d

unsigned long use(d::Holder &h, unsigned long &n, char *p) {
  h.step<unsigned long>(n, p, p + 8, 4ul);
  return n;
}
