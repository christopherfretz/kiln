// Main rejects at 22 and 19; clang 22/19 and g++ 13/14/16.1 accept (-std=c++20).
template <class T> constexpr bool value = T::nope;
template <class T> concept yes = true;
template <class T> concept bad = value<T>;
template <class T> concept C = requires { requires yes<T> || bad<T>; };
static_assert(C<int>);
int main() {}
