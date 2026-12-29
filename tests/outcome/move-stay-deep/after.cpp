namespace old::pkg::inner::detail { int keep() { return 9; } }
namespace app::pkg {
inline namespace v { int get() { return old::pkg::inner::detail::keep(); } }
}
