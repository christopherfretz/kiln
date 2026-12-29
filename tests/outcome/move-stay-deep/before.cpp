namespace old::pkg {
namespace inner::detail { int keep() { return 9; } }
inline namespace v { int get() { return inner::detail::keep(); } }
}
