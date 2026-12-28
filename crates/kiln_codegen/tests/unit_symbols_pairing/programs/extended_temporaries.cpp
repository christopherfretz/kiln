// The guard of a variable that extends the lifetime of a temporary.
namespace std {
template <class T> class initializer_list {
    const T* p; decltype(sizeof 0) n;
};
}
int sink(int);
struct D { int i; constexpr D(int i) : i(i) {} ~D(); };
struct E { int i; E(int); ~E(); };
struct W { const D& r; };
struct X { const E& r; };
inline std::initializer_list<D> il = {D{1}};
inline W w{D{2}};
struct S { static inline W m{D{3}}; };
inline std::initializer_list<E> runs_il = {E{1}};
inline X runs_w{E{2}};
struct T { static inline X m{E{3}}; };
inline const D& ref = D{4};
// No temporary outlives these.
inline D object{5};
inline int number = E{6}.i;
struct U { static inline E m{7}; };
void* use(int i) {
    void* all[] = {&il, &w, &S::m, &runs_il, &runs_w, &T::m, (void*)&ref, &object, &number, &U::m};
    return all[i];
}
