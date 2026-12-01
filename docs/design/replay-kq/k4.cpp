namespace acme { void g(int) {} }
namespace acme { struct M { friend void g(int) {} }; }
