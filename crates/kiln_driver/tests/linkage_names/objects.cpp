int g();
inline const int &r = g();
template<class T> const T &rt = T(g());
const int &private_temp = g();

struct P { int x; };
template<P p> const P* addr() { return &p; }
template<P p> int read() { return p.x; }
template<P... ps> int pack() { return (ps.x + ...); }

// Passing the same value without referring to its object is not a use.
template<P p> int ignore() { return 1; }
template<P... ps> int count() { return sizeof...(ps); }
int use() {
  return ignore<P{1}>() + count<P{1}, P{2}>() + r + rt<int> + private_temp + addr<P{1}>()->x + read<P{1}>()
       + read<P{2}>() + pack<P{1}, P{2}, P{1}>();
}
