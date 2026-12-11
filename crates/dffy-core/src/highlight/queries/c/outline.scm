; What a header declares, for C and, after its own patterns, C++:
; prototypes, then `extern` variables. A prototype is named before its
; parameters, not in parentheses with a `*`, which makes a variable.

(declaration
  declarator: (function_declarator declarator: (identifier)) @declarator) @definition.function

(declaration
  declarator: (pointer_declarator
    declarator: (function_declarator declarator: (identifier))) @declarator) @definition.function

(declaration
  declarator: (pointer_declarator
    declarator: (pointer_declarator
      declarator: (function_declarator declarator: (identifier)))) @declarator) @definition.function

(declaration
  (storage_class_specifier) @extern
  declarator: (_) @declarator
  (#eq? @extern "extern")) @definition.variable
