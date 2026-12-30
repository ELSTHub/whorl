import { forwardRef, type HTMLAttributes } from 'react';

export interface AriaTableProps extends HTMLAttributes<HTMLDivElement> {
  rowCount?: number;
  colCount?: number;
}

export const AriaTable = forwardRef<HTMLDivElement, AriaTableProps>(function AriaTable(
  { rowCount, colCount, ...props },
  ref
) {
  return (
    <div
      ref={ref}
      role="table"
      aria-rowcount={rowCount}
      aria-colcount={colCount}
      {...props}
    />
  );
});

export type AriaTableRowGroupProps = HTMLAttributes<HTMLDivElement>;

export const AriaTableRowGroup = forwardRef<HTMLDivElement, AriaTableRowGroupProps>(
  function AriaTableRowGroup(props, ref) {
    return <div ref={ref} role="rowgroup" {...props} />;
  }
);

export interface AriaTableRowProps extends HTMLAttributes<HTMLDivElement> {
  rowIndex?: number;
}

export const AriaTableRow = forwardRef<HTMLDivElement, AriaTableRowProps>(function AriaTableRow(
  { rowIndex, ...props },
  ref
) {
  return <div ref={ref} role="row" aria-rowindex={rowIndex} {...props} />;
});

export type AriaTableColumnHeaderProps = HTMLAttributes<HTMLDivElement>;

export const AriaTableColumnHeader = forwardRef<HTMLDivElement, AriaTableColumnHeaderProps>(
  function AriaTableColumnHeader(props, ref) {
    return <div ref={ref} role="columnheader" {...props} />;
  }
);

export interface AriaTableCellProps extends HTMLAttributes<HTMLDivElement> {
  colSpan?: number;
}

export const AriaTableCell = forwardRef<HTMLDivElement, AriaTableCellProps>(function AriaTableCell(
  { colSpan, ...props },
  ref
) {
  return <div ref={ref} role="cell" aria-colspan={colSpan} {...props} />;
});
