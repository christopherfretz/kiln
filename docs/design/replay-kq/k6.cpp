namespace other { void g(int) {} int x; }
namespace acme { using other::g; using other::x; }
namespace acme { void g(int) {} }
