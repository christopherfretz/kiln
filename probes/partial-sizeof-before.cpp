namespace c {
template <class T> concept Z = sizeof(T) < 100;
template <class T> concept W = sizeof(T) < 200;
template <class T> concept Y = Z<T>;
template <class T> concept X = Y<T> && W<T>;
}
template <class T> concept P = sizeof(T) > 0;
template <class T> struct Pr;
template <class T> requires (P<T> || c::X<T>) struct Pr<T> { char a[1]; };
template <class T> requires (P<T> || c::Y<T>) struct Pr<T> { char a[8]; };
template <class T> struct Q { static constexpr int v = sizeof(Pr<T>); };
int main() { return Q<int>::v; }
