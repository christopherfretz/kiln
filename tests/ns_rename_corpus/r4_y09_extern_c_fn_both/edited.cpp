// RENAME llvm -> mason
namespace mason { extern "C" int puts(const char*); }
namespace mason { extern "C" int puts(const char*); int f() { return puts("x"); } }
