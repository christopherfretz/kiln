// `N::Late` is complete only after the first use of `v<int>`.
namespace N { struct Late; }
template <class T, class = void> struct Complete { static constexpr int value = 1; };
template <class T> struct Complete<T, decltype(void(sizeof(T)))> { static constexpr int value = 2; };
template <class T> int v = Complete<T>::value;
int first = v<N::Late>;
namespace N { struct Late { int i; }; }
int main() { return v<N::Late>; }
