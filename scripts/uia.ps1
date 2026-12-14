<#
  Drives a running MyClicker window through UI Automation, the same interface
  screen readers use. Handy for checking accessible names and states, and for
  scripted smoke tests.

    .\scripts\uia.ps1                                  # print the control tree
    .\scripts\uia.ps1 -Action invoke -Name "Settings"  # press, select, toggle or expand
    .\scripts\uia.ps1 -Action set -Name "X coordinate" -Value 500
    .\scripts\uia.ps1 -Action focus -Name "Start"
    .\scripts\uia.ps1 -Action close
#>
param([ValidateSet("dump", "invoke", "set", "focus", "close")][string]$Action = "dump", [string]$Name = "", [string]$Value = "")
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$AE = [System.Windows.Automation.AutomationElement]
$root = $AE::RootElement
$cond = New-Object System.Windows.Automation.PropertyCondition($AE::ClassNameProperty, "MyClicker.Main")
$win = $root.FindFirst([System.Windows.Automation.TreeScope]::Children, $cond)
if (-not $win) { Write-Output "window not found"; exit 1 }
$walker = [System.Windows.Automation.TreeWalker]::ControlViewWalker

function Describe($e) {
    $c = $e.Current
    $type = $c.ControlType.ProgrammaticName -replace "ControlType\.", ""
    $extra = @()
    try { $v = $e.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern); $extra += "value='" + $v.Current.Value + "'" } catch {}
    try { $t = $e.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern); $extra += "toggle=" + $t.Current.ToggleState } catch {}
    try { $s = $e.GetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern); if ($s.Current.IsSelected) { $extra += "selected" } } catch {}
    try { $x = $e.GetCurrentPattern([System.Windows.Automation.ExpandCollapsePattern]::Pattern); $extra += "expand=" + $x.Current.ExpandCollapseState } catch {}
    if (-not $c.IsEnabled) { $extra += "disabled" }
    if ($c.HasKeyboardFocus) { $extra += "FOCUSED" }
    if ($c.HelpText) { $extra += "help='" + $c.HelpText + "'" }
    "$type '$($c.Name)' $($extra -join ' ')"
}

function Dump($e, $depth) {
    $child = $walker.GetFirstChild($e)
    while ($child) {
        ("  " * $depth) + (Describe $child)
        Dump $child ($depth + 1)
        $child = $walker.GetNextSibling($child)
    }
}

function FindByName($n) {
    $c = New-Object System.Windows.Automation.PropertyCondition($AE::NameProperty, $n)
    $win.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $c)
}

switch ($Action) {
    "dump" { Describe $win; Dump $win 1 }
    "close" { $win.GetCurrentPattern([System.Windows.Automation.WindowPattern]::Pattern).Close(); "close sent" }
    "focus" { $e = FindByName $Name; $e.SetFocus(); "focused $Name" }
    "invoke" {
        $e = FindByName $Name
        if (-not $e) { "not found: $Name"; exit 1 }
        try { $e.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke(); "invoked $Name" }
        catch {
            try { $e.GetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern).Select(); "selected $Name" }
            catch {
                try { $e.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Toggle(); "toggled $Name" }
                catch {
                    try {
                        $x = $e.GetCurrentPattern([System.Windows.Automation.ExpandCollapsePattern]::Pattern)
                        if ($x.Current.ExpandCollapseState -eq "Collapsed") { $x.Expand() } else { $x.Collapse() }
                        "expand/collapse $Name"
                    } catch { "no action for $Name : $_" }
                }
            }
        }
    }
    "set" {
        $e = FindByName $Name
        if (-not $e) { "not found: $Name"; exit 1 }
        $e.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).SetValue($Value); "set $Name = $Value"
    }
}
