; Members a class or a struct only declares, its constructors, destructor
; and operators among them: the file that defines them may not be the one
; that changed.

(class_specifier
  name: (type_identifier) @container
  body: (field_declaration_list [
    (field_declaration
      declarator: (function_declarator
        declarator: [(field_identifier) (operator_name)]) @declarator) @definition.method
    (field_declaration
      declarator: (pointer_declarator
        declarator: (function_declarator declarator: (field_identifier))) @declarator) @definition.method
    (field_declaration
      declarator: (reference_declarator
        (function_declarator declarator: [(field_identifier) (operator_name)])) @declarator) @definition.method
    (declaration
      declarator: (function_declarator
        declarator: [(identifier) (destructor_name)]) @declarator) @definition.method
    (template_declaration
      (declaration declarator: (function_declarator) @declarator) @definition.method)
  ]))

(struct_specifier
  name: (type_identifier) @container
  body: (field_declaration_list [
    (field_declaration
      declarator: (function_declarator
        declarator: [(field_identifier) (operator_name)]) @declarator) @definition.method
    (field_declaration
      declarator: (pointer_declarator
        declarator: (function_declarator declarator: (field_identifier))) @declarator) @definition.method
    (field_declaration
      declarator: (reference_declarator
        (function_declarator declarator: [(field_identifier) (operator_name)])) @declarator) @definition.method
    (declaration
      declarator: (function_declarator
        declarator: [(identifier) (destructor_name)]) @declarator) @definition.method
    (template_declaration
      (declaration declarator: (function_declarator) @declarator) @definition.method)
  ]))
