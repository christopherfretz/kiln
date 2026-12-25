// A shared reference to an element of an array, not constant only because of the
// division by zero, in each kind of block and at file scope, and one that
// extends a temporary.
constexpr int a[2] = {3, 4};
constexpr const int &at(double x) { return a[x / 0.0 > 0]; }
namespace N {
inline const int &element = at(1);
inline const int &temporary = at(1) + 1;
}
extern "C++" {
inline const int &linkage = at(1);
namespace {
inline const int &internal = at(1);
}
}
inline const int &file = at(1);
inline const int &file_temporary = at(1) + 1;
int main() {
  return N::element + N::temporary * 2 + linkage * 3 + internal * 4 + file * 5 + file_temporary * 6;
}
