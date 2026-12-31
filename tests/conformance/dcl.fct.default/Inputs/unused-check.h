// A destructor whose call to the deleter checks B's completeness.
template<class T> struct D {
  constexpr void operator()(T* p) const {
    static_assert(sizeof(T) > 0, "incomplete");
    delete p;
  }
};
template<class T> struct U {
  T* p = nullptr;
  constexpr U() = default;
  constexpr U(decltype(nullptr)) {}
  constexpr ~U() { if (p) D<T>()(p); }
};
struct B;
void f(U<B> b = nullptr);
