// More ways to something that comes after the first use, one variable for each, and nothing else late.
struct Constructed { int n; constexpr Constructed(int); };
struct Part { constexpr ~Part(); };
struct Whole { Part part; };
struct Base { virtual constexpr int f() const { return 1; } };
struct Derived : Base { constexpr int f() const override; };
constexpr int call(const Base &b) { return b.f(); }
constexpr void empty(int);
template <class T> constexpr void empty_template(T);
extern const int constant;

template <class T> int constructor = Constructed(sizeof(T)).n;
template <class T> int part = (Whole(), sizeof(T));
template <class T> int virtual_before = Derived().f() + call(Derived()) + sizeof(T);
template <class T> int body = (empty(sizeof(T)), 4);
template <class T> int template_body = (empty_template(T()), 4);
template <class T> int variable = constant + sizeof(T);

void instantiated_before() { empty_template(1); }
int first() {
  return constructor<int> + part<int> + virtual_before<int> + body<int> +
         template_body<int> + variable<int>;
}

constexpr Constructed::Constructed(int x) : n(x) {}
constexpr Part::~Part() {}
constexpr int Derived::f() const { return 2; }
constexpr void empty(int) {}
template <class T> constexpr void empty_template(T) {}
const int constant = 3;
int main() { return first(); }
