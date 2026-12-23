struct I; struct A { A(int); virtual void p() = 0; };
struct M { int v; operator int() const; };
int operator!=(long, const M&);
template <class T> I operator==(const T&, int) { return {}; }
int k = 1 != M{};
int k2 = M{} != 1;
