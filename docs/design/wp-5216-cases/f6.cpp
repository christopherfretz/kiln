template <class T> struct H {
  T v;
  friend int fb(const H& h) {
    int s = 0;
    T arr[2] = {h.v, 1};
    for (auto e : arr) s += e;
    while (T w = 0) s += w;
    switch (T sw = h.v) { default: s += sw; }
    return s;
  }
};
H<int> hi;
int use() { return fb(hi); }
