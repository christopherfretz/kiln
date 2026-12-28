// What is declared after the first use, but the initializers do not evaluate: a member function of a class in a
// function, a default argument that the call gives, a place inside the template that the use instantiates. No mark.
namespace N { struct A { constexpr operator long() const { return 1; } }; }
int late(long);
constexpr int early(int x) { return x; }
template <class T> constexpr int class_in_function() {
  struct Local { static int unused() { return late(T()); } };
  return sizeof(Local);
}
template <class T> constexpr int given(int x, int y = late(T())) { return x + y; }
template <class T> int local_class = class_in_function<T>();
template <class T> int argument = given<T>(1, 2);
template <class T> constexpr bool small = sizeof(T) < 8;
template <class T> requires small<T> int constrained(T) { return 1; }
template <class T> int checks() { return constrained(T()); }
int first = 0;
int use() { return first + local_class<N::A> + argument<N::A> + checks<N::A>(); }
namespace N { int late(A) { return 100; } }
int main() { return use(); }
