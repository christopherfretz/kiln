int g();
inline const int &r = g();
template<class T> const T &rt = T(g());
const int &private_temp = g();

struct P { int x; };
template<P p> const P* addr() { return &p; }
template<P p> int read() { return p.x; }
template<P... ps> int pack() { return (ps.x + ...); }

int use() {
  return r + rt<int> + private_temp + addr<P{1}>()->x + read<P{1}>()
       + read<P{2}>() + pack<P{1}, P{2}, P{1}>();
}
