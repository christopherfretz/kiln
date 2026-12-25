export module frre:ipart;
export namespace ipart { struct E; }
namespace ipart { int g(E &); struct E { friend int g(E &); }; }
