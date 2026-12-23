struct I; struct A { A(int); virtual void p() = 0; };
struct M { int v; operator int() const; };
int operator!=(long, const M&);
template <class T> bool operator==(const T&, int x) { return x; } template <class T> int operator==(const T&, int x) { return x; }
int k = 1 != M{};
int k2 = M{} != 1;
