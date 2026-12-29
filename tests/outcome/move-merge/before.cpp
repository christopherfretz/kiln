namespace acme { inline int there() { return 3; } }
namespace legacy { inline int g() { return 4; } }
int main() { return acme::there() + legacy::g() - 7; }
