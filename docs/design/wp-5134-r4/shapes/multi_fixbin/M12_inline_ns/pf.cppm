export module pf; export namespace n { inline namespace v1 { template <class T> class C { template <class U> friend class Fresh; friend void fresh(int); }; } }
