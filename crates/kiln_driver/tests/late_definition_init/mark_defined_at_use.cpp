// Functions defined at their first use, here after `late` is defined; the instantiations that `before` needs use
// them again, so the variables are needed before.
constexpr int late();
template <class T> int by_constexpr = late();
template <class T> int by_deduced = late();
template <class T> int by_inherited = late();

template <class T> constexpr int defined(int i) { return i ? by_constexpr<T> : 3; }
template <class T> auto deduced() { return by_deduced<T>; }
struct Base { int n; template <class T> Base(T) : n(by_inherited<T>) {} };
struct Inherits : Base { using Base::Base; };
template <class T> int uses() { return defined<T>(1) + deduced<T>() + Inherits(T()).n; }

int before() { return uses<int>(); }
constexpr int late() { return 5; }
int after() { return defined<int>(1) + deduced<int>() + Inherits(1).n; }
int main() { return before() + after(); }
