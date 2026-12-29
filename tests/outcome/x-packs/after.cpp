int sum(int, int);
int sum(int, int, int);
template<class... T> int all(T... v) { return sum(v...); }
template<class... T> int count(T... v) { return sizeof...(v); }
template<class... T> int fold(T... v) { return (v + ...); }
template<class... T> auto second(T... v) { return v...[0]; }
int use() { return all(1, 2) + count(1, 2) + fold(1, 2) + second(1, 3); }
