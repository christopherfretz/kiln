using info = decltype(^^int);
namespace legacy { struct T { int m; }; void on_open(); }
namespace dest {  }
namespace legacy { using A = T; using dest::operator""_k; }
