namespace other { void g(int) {} int x; }
namespace acme { using other::g; using other::x; }
namespace acme { int x; }
