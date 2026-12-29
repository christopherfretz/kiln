namespace acme { inline int g() { return 3; } }
namespace legacy { inline int g() { return 4; } }
int main() { return acme::g() + legacy::g() - 7; }
