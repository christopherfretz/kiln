module frre:part;
namespace part { struct E; int g(E &); struct E { friend int g(E &); }; }
