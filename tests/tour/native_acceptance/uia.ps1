param(
    [Parameter(Mandatory)][Int64]$Window,
    [Parameter(Mandatory)][Int32]$TargetPid,
    [ValidateSet('Tree', 'Focused', 'Invoke', 'Select', 'Expand', 'Collapse', 'Focus', 'Stateful')][String]$Action = 'Tree',
    [String]$Name
)

$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$elementType = [System.Windows.Automation.AutomationElement]
$ariaRoleProperty = [System.Windows.Automation.AutomationProperty]::LookupById(30101)
$walker = [System.Windows.Automation.TreeWalker]::RawViewWalker
$root = $elementType::FromHandle([IntPtr]::new($Window))
if ($root.Current.ProcessId -ne $TargetPid) { throw 'UIA 根窗口 PID 不匹配' }

function Read-Element($Element, $Path) {
    $current = $Element.Current
    $bounds = $current.BoundingRectangle
    $rect = if (!$bounds.IsEmpty) { @($bounds.X, $bounds.Y, $bounds.Width, $bounds.Height) }
    $patterns = @($Element.GetSupportedPatterns() | ForEach-Object {
        $_.ProgrammaticName -replace 'PatternIdentifiers\.Pattern$', ''
    })
    $selected = if ($patterns -contains 'SelectionItem') {
        $Element.GetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern).Current.IsSelected
    }
    $toggled = if ($patterns -contains 'Toggle') {
        $Element.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Current.ToggleState.ToString()
    }
    $expansion = if ($patterns -contains 'ExpandCollapse') {
        $Element.GetCurrentPattern([System.Windows.Automation.ExpandCollapsePattern]::Pattern).Current.ExpandCollapseState.ToString()
    }
    $ariaRole = if ($null -ne $ariaRoleProperty) {
        $Element.GetCurrentPropertyValue($ariaRoleProperty, $true)
    }
    [Ordered]@{
        path = $Path
        name = $current.Name
        role = ($current.ControlType.ProgrammaticName -replace '^ControlType\.', '')
        aria_role = $ariaRole
        automation_id = $current.AutomationId
        framework = $current.FrameworkId
        help_text = $current.HelpText
        pid = $current.ProcessId
        focusable = $current.IsKeyboardFocusable
        focused = $current.HasKeyboardFocus
        enabled = $current.IsEnabled
        offscreen = $current.IsOffscreen
        selected = $selected
        toggled = $toggled
        expansion = $expansion
        rect = $rect
        patterns = $patterns
    }
}

if ($Action -eq 'Focused') {
    $focused = $elementType::FocusedElement
    if ($null -ne $focused -and $focused.Current.ProcessId -eq $TargetPid) {
        Read-Element $focused 'focused' | ConvertTo-Json -Depth 5 -Compress
    } else {
        '{"focused_target":false}'
    }
    return
}

$queue = [Collections.Generic.Queue[object]]::new()
$nodes = [Collections.Generic.List[object]]::new()
$queue.Enqueue(@($root, '0'))
while ($queue.Count -gt 0 -and $nodes.Count -lt 1000) {
    $element, $path = $queue.Dequeue()
    try {
        $entry = if ($Action -in @('Tree', 'Stateful') -or $element.Current.Name -ceq $Name) {
            Read-Element $element $path
        }
    }
    catch [System.Windows.Automation.ElementNotAvailableException] { continue }
    if ($Action -eq 'Tree') { $nodes.Add($entry) }
    if ($Action -eq 'Stateful' -and $null -ne $entry.toggled) { $nodes.Add($entry) }
    if ($null -ne $entry -and $entry.pid -eq $TargetPid -and $entry.name -ceq $Name -and $entry.enabled) {
        if ($Action -eq 'Invoke') {
            $pattern = $null
            if ($element.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$pattern)) {
                $pattern.Invoke()
                @{ invoked = $entry } | ConvertTo-Json -Depth 5 -Compress
                return
            }
        } elseif ($Action -eq 'Select') {
            $pattern = $null
            if ($element.TryGetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern, [ref]$pattern)) {
                $pattern.Select()
                @{ selected = $entry } | ConvertTo-Json -Depth 5 -Compress
                return
            }
        } elseif ($Action -in @('Expand', 'Collapse')) {
            $pattern = $null
            if ($element.TryGetCurrentPattern([System.Windows.Automation.ExpandCollapsePattern]::Pattern, [ref]$pattern)) {
                if ($Action -eq 'Expand') {
                    $pattern.Expand()
                    @{ expanded = $entry } | ConvertTo-Json -Depth 5 -Compress
                } else {
                    $pattern.Collapse()
                    @{ collapsed = $entry } | ConvertTo-Json -Depth 5 -Compress
                }
                return
            }
        } elseif ($Action -eq 'Focus' -and $entry.focusable -and !$entry.offscreen) {
            $element.SetFocus()
            @{ focus_requested = $entry } | ConvertTo-Json -Depth 5 -Compress
            return
        }
    }

    $index = 0
    $child = $walker.GetFirstChild($element)
    while ($null -ne $child) {
        $queue.Enqueue(@($child, "$path.$index"))
        $child = $walker.GetNextSibling($child)
        $index++
    }
}

if ($Action -in @('Tree', 'Stateful')) {
    @{ nodes = $nodes.ToArray(); truncated = ($queue.Count -gt 0) } | ConvertTo-Json -Depth 5 -Compress
} else {
    @{ unavailable = $Name } | ConvertTo-Json -Compress
}
