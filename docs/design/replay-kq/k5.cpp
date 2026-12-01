namespace other { void g(int) {} int x; }
namespace acme { using namespace other; }
namespace acme { void g(int) {} int x; }
