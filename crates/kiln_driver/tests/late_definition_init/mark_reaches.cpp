// One variable for each way to something that comes after the first use, and nothing else late.
struct Late;
template <class T> struct To { using type = Late; };
template <class T> using L = typename To<T>::type;
constexpr int late(int);

template <class T> struct Based : L<T> { static constexpr int one() { return 1; } };
template <class T> struct Holds { L<T> member; };
struct Destroyed { int x = 1; constexpr ~Destroyed(); };
struct Polymorphic { virtual constexpr int f() const { return late(1); } };
struct Defaulted { int x = late(1); };
template <class T> concept Exists = sizeof(T *) > 0;
template <class...> constexpr int count = 1;
constexpr int call(const Polymorphic &p) { return p.f(); }
struct Target;
extern const char completed[];

template <class T> int call_ = late(sizeof(T));
template <class T> int named = &late == nullptr;
template <class T> int base = sizeof(Based<T>);
template <class T> int context = Based<T>::one();
template <class T> int field = sizeof(Holds<T>);
template <class T> int element = sizeof(L<T>[2]);
template <class T> int destructor = Destroyed{}.x + sizeof(T);
template <class T> int member_init = Defaulted{}.x + sizeof(T);
template <class T> int virtual_after = call(Polymorphic{}) + sizeof(T);
template <class T> int deleted = [] { auto *p = new L<T>; delete p; return 1; }();
template <class T> int trait = __is_empty(L<T>);
template <class T> int concept_ = Exists<L<T>>;
template <class T> int argument = count<L<T>>;
template <class T> int pack = count<int, L<T>>;
template <class T> int cast = static_cast<Target *>(static_cast<L<T> *>(nullptr)) == nullptr;
template <class T> int array = &completed[sizeof(T)] - completed;

int first() {
  return call_<int> + named<int> + base<int> + context<int> + field<int> + element<int> + destructor<int> +
         member_init<int> + virtual_after<int> + deleted<int> + trait<int> + concept_<int> + argument<int> +
         pack<int> + cast<int> + array<int>;
}

struct Target {};
struct Late : Target {};
constexpr int late(int x) { return x; }
constexpr Destroyed::~Destroyed() {}
extern const char completed[9];
const char completed[9] = {};
int main() { return first(); }
