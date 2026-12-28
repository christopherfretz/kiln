#pragma once
using size_t = decltype(sizeof 0);
inline constexpr void *operator new(size_t, void *p) noexcept { return p; }
namespace std {
template<class T> struct allocator {
  constexpr T *allocate(size_t n) { return static_cast<T *>(::operator new(n * sizeof(T))); }
  constexpr void deallocate(T *p, size_t) { ::operator delete(p); }
};
template<class T, class A = allocator<T>> class vector {
  T *b = nullptr; T *e = nullptr; T *c = nullptr;
public:
  using value_type = T; using size_type = size_t;
  constexpr vector() noexcept = default;
  constexpr ~vector() { if (b) A().deallocate(b, size_type(c - b)); }
  constexpr size_type size() const noexcept { return size_type(e - b); }
  constexpr const T &operator[](size_type i) const noexcept { return b[i]; }
};
template<class T> struct optional {
  T val{}; bool engaged = false;
  constexpr optional() = default;
  template<class U> constexpr optional(U &&v) : val(static_cast<U &&>(v)), engaged(true) {}
};
namespace meta {
using info = decltype(^^int);
class access_context {
  info scope; info designating;
  consteval access_context(info s, info d) noexcept : scope(s), designating(d) {}
public:
  static consteval access_context current() noexcept;
  consteval info scope_() const noexcept { return scope; }
  static consteval access_context unchecked() noexcept { return {info(), info()}; }
};
struct data_member_options {
  struct name_type {
    bool u8 = false; const char8_t *u8p = nullptr; size_t u8n = 0; const char *p = nullptr; size_t n = 0;
    constexpr name_type() = default;
    consteval name_type(const char *s) : p(s), n(__builtin_strlen(s)) {}
  };
  optional<name_type> name; optional<int> alignment; optional<int> bit_width; bool no_unique_address = false;
};
consteval info data_member_spec(info type, data_member_options options);
consteval vector<info> members_of(info r, access_context ctx);
consteval vector<info> bases_of(info r, access_context ctx);
consteval vector<info> parameters_of(info r);
consteval vector<info> annotations_of(info r);
consteval info variable_of(info r);
consteval info parent_of(info r);
consteval info current_function();
consteval info current_class();
consteval info type_of(info r);
consteval info dealias(info r);
template<class T> consteval info reflect_constant(const T &v);
template<class T> consteval info reflect_object(T &v);
template<class R> consteval info substitute(info templ, R &&args);
}
}
