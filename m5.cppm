module;
namespace a { struct T { char c[1]; }; }
using a::T;
export module m5;
export int in_module() { return sizeof(T); }
