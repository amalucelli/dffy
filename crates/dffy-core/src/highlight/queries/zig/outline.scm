; The members of the type a function makes (`fn List(comptime T: type) type`),
; with the function as their @container.

(function_declaration
  name: (identifier) @container
  body: (block
    (expression_statement
      (return_expression [
        (struct_declaration [
          (container_field name: (identifier) @name) @definition.field
          (function_declaration name: (identifier) @name) @definition.method
          (variable_declaration ["const" "var"] . (identifier) @name) @definition.constant
        ])
        (union_declaration [
          (container_field name: (identifier) @name) @definition.field
          (function_declaration name: (identifier) @name) @definition.method
        ])
        (enum_declaration [
          (container_field name: (identifier) @name) @definition.enumerator
          (function_declaration name: (identifier) @name) @definition.method
        ])
      ]))))
