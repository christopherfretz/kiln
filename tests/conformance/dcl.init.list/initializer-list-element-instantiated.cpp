// [dcl.init.list]/5, [temp.inst]/2: the elements of a std::initializer_list
// are objects of its element type, so a class template specialization is
// instantiated there if nothing completed it before. kiln did not, took it for
// an aggregate and rejected the list (WP-5869). An argument that is no list,
// an empty list and a template that is not instantiated need no elements, and
// an incomplete element type removes a candidate.
//@ std: c++17
//@ args: -w
namespace std {
using size_t = decltype(sizeof(0));
template <class E> class initializer_list {
  const E *b;
  size_t n;

public:
  constexpr initializer_list() : b(nullptr), n(0) {}
  constexpr size_t size() const { return n; }
};
}
template <class T> struct Element {
  constexpr Element(T) {}
};
template <class T> struct Converting {
  template <class U> Converting(U);
};
template <class T> struct Pair {
  T a, b;
};
template <class T> struct Error {
  Error(int);
  typename T::type member;
};
struct Incomplete;

std::initializer_list<Element<char>> variable = {'1', '2'};
constexpr std::initializer_list<Element<int>> constant = {1, 2};
static_assert(constant.size() == 2);
std::initializer_list<Converting<int>> converting = {1, 2.0, "3"};
std::initializer_list<Pair<Element<long>>> nested = {{1L, 2L}, {3L, 4L}};
template <class T> using Two = T[2];
std::initializer_list<Two<Element<unsigned long>>> array_element = {{1ul, 2ul}};
std::initializer_list<const Element<short>> const_element = {short(1)};
auto *allocated = new std::initializer_list<Element<float>>{1.0f};
std::initializer_list<Element<double>> returned() { return {1.0}; }
int parameter(std::initializer_list<Element<bool>> = {true});
struct FromList {
  FromList(std::initializer_list<Element<unsigned>>);
};
FromList from_list{1u, 2u};
template <class T> auto detected(int) -> decltype(std::initializer_list<T>{1}, 1);
template <class T> char detected(...);
static_assert(sizeof(detected<Element<long long>>(0)) == sizeof(int));
static_assert(sizeof(detected<Incomplete>(0)) == 1);

int overloaded(std::initializer_list<Error<int>>);
int overloaded(int);
int one = overloaded(1);
int elsewhere(std::initializer_list<Incomplete>);
int elsewhere(std::initializer_list<int>);
int two = elsewhere({1, 2});
void empty() {
  int f(std::initializer_list<Error<int>>);
  f({});
}
template <class T> void never_instantiated() {
  std::initializer_list<Error<T>> l = {1};
}
