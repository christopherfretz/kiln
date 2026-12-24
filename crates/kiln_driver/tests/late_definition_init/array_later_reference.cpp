// A reference to an element of an array whose bound comes later is data, and
// so is what holds the reference's address or refers through it. The value of
// the element is not known at the declaration.
extern const int a[];
constexpr int table[4] = {5, 6, 7, 8};
const int &element = a[1];
const int &by_difference = table[&a[3] - a];
const int *to_element = &element;
const int *to_difference = &by_difference;
const int &chained = element;
struct R {
  const int *p;
  constexpr R(const int &r) : p(&r) {}
};
R object(element);
int value = element;
namespace N {
const int &inner = table[&a[2] - a];
const int *to_inner = &inner;
}
inline const int **in_inline() {
  static const int &local = a[2];
  static const int *to_local = &local;
  return &to_local;
}
extern const int a[4] = {1, 2, 3, 4};
int main() {
  return *to_element + *to_difference + chained + *object.p + value + *N::to_inner + **in_inline();
}
